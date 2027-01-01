//! Replays what the Python service answered, request by request (`fixtures/contract`).

use std::path::PathBuf;

use axum::body::Body;
use axum::http::Request;
use base64::Engine as _;
use http_body_util::BodyExt;
use omr_api::{App, Config};
use serde_json::Value;
use tower::ServiceExt;

fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")
}

/// The samples lie under `fixtures/` since the cases were recorded
fn moved(path: &str) -> PathBuf {
    match path.strip_prefix("samples/") {
        Some(rest) => root().join("fixtures/samples").join(rest),
        None => root().join(path),
    }
}

fn request(case: &Value) -> Request<Body> {
    let mut request = Request::builder()
        .method(case["method"].as_str().unwrap())
        .uri(case["path"].as_str().unwrap());
    for (name, value) in case["headers"].as_object().unwrap() {
        request = request.header(name, value.as_str().unwrap());
    }
    let Some(parts) = case["parts"].as_array() else {
        let body = case["body"].as_str().unwrap_or_default().to_owned();
        return request.body(Body::from(body)).unwrap();
    };
    let mut body = Vec::new();
    for part in parts {
        let field = part["field"].as_str().unwrap();
        body.extend_from_slice(
            format!("--XX\r\nContent-Disposition: form-data; name=\"{field}\"").as_bytes(),
        );
        if let Some(name) = part["filename"].as_str() {
            body.extend_from_slice(
                format!("; filename=\"{name}\"\r\nContent-Type: application/octet-stream")
                    .as_bytes(),
            );
        }
        body.extend_from_slice(b"\r\n\r\n");
        if let Some(path) = part["path"].as_str() {
            body.extend(std::fs::read(moved(path)).unwrap());
        } else if let Some(data) = part["base64"].as_str() {
            body.extend(
                base64::engine::general_purpose::STANDARD
                    .decode(data)
                    .unwrap(),
            );
        } else {
            body.extend_from_slice(part["text"].as_str().unwrap().as_bytes());
        }
        body.extend_from_slice(b"\r\n");
    }
    body.extend_from_slice(b"--XX--\r\n");
    request
        .header("content-type", "multipart/form-data; boundary=XX")
        .body(Body::from(body))
        .unwrap()
}

/// Every answer that is deliberately not the old one, with what it is now. Listed for
/// clients in `docs/MIGRATION.md`.
const DIFFERENT: [(&str, &str); 5] = [
    // a file name with a NUL byte: still refused with 400, now before the name is looked at
    ("null_byte_extension", r#""error_code":"bad_request""#),
    // the picture is too large, which used to be reported as corrupt
    ("pixel_bomb", "is too large (20000x20000)"),
    // the same objects inside the cells, keys in alphabetical order
    (
        "blank_batch_csv",
        "error,a.png,Sheet not found in image,marker_not_found,\"{'confidence': None",
    ),
    // a sheet read without doubt was queued for review because of the wrong template
    (
        "v2_batch",
        r#""review_queue":[{"file_name":"sheet.png","reasons":["processing_error"#,
    ),
    // called valid, though it has no field to read
    (
        "validate_blocks_empty",
        "'fieldBlocks' is empty: there is nothing to read",
    ),
];

/// Same keys and kinds of values; numbers, pictures and lists of findings may differ
fn same_shape(path: &str, old: &Value, new: &Value, wrong: &mut Vec<String>) {
    match (old, new) {
        (Value::Object(old), Value::Object(new)) => {
            let added = new.keys().filter(|key| !old.contains_key(*key));
            for key in old.keys().chain(added) {
                match (old.get(key), new.get(key)) {
                    (Some(a), Some(b)) => same_shape(&format!("{path}.{key}"), a, b, wrong),
                    (a, _) => wrong.push(format!(
                        "{path}.{key} {}",
                        if a.is_some() { "is gone" } else { "is new" }
                    )),
                }
            }
        }
        (Value::Array(old), Value::Array(new)) => {
            if let (Some(a), Some(b)) = (old.first(), new.first()) {
                same_shape(&format!("{path}[]"), a, b, wrong);
            }
        }
        (old, new) => {
            // an answer or a file name must be the same, a finding only of the same kind
            let exact = path.contains("response.") || path.ends_with("file_name");
            // Python left out the confidence of joined fields when it mixed up two templates
            let known = path.contains(".review.fields.") && old.is_null();
            let same = std::mem::discriminant(old) == std::mem::discriminant(new);
            if (exact && old != new) || !(same || known) {
                wrong.push(format!("{path}: {old} became {new}"));
            }
        }
    }
}

/// The recording has the review of the second printed sheet made with the fields of the
/// first one: joined fields without status, and digits of `000454` taken for several marks
fn joined_with_wrong_template(message: &str) -> bool {
    ["ExamNo", "KurumNo", "PhoneNumber"]
        .iter()
        .any(|field| message.ends_with(&format!(".review.fields.{field}.status is new")))
}

/// Keys that only the new service gives, in every result of a sheet that was read
fn deliberately_new(message: &str) -> bool {
    let keys = [
        "photo_warnings",
        "retake",
        "metadata.template",
        "digits",
        "usable",
    ];
    keys.iter()
        .any(|key| message.ends_with(&format!(".{key} is new")))
}

fn compare(case: &Value, status: u16, headers: &axum::http::HeaderMap, body: &[u8]) -> Vec<String> {
    let mut wrong = Vec::new();
    let expect = &case["expect"];
    if expect["status"] != status {
        wrong.push(format!("status {} became {status}", expect["status"]));
    }
    for name in [
        "content-type",
        "access-control-allow-origin",
        "content-disposition",
    ] {
        let key = if name == "content-type" {
            "content_type"
        } else {
            name
        };
        let new = headers.get(name).map(|v| v.to_str().unwrap());
        if expect[key].as_str() != new {
            wrong.push(format!("{name}: {} became {new:?}", expect[key]));
        }
    }
    let exact = case["compare"] == "exact";
    if let Some(old) = expect["text"].as_str() {
        let new = String::from_utf8_lossy(body);
        // columns that only the new service gives come after all old ones
        let added = ",needs_review,review_reasons,review_fields,retake_reasons";
        let new: String = match new.split_once('\n') {
            Some((head, rest)) if head.ends_with(added) => {
                let row = rest.trim_end().rsplitn(5, ',').last().unwrap_or_default();
                format!("{}\n{row}\n", head.trim_end_matches(added))
            }
            _ => new.into_owned(),
        };
        // Python wrote the columns of single results in a random order
        let table = |text: &str| -> Vec<(String, String)> {
            let mut lines = text.lines().map(|l| l.split(',').map(str::to_owned));
            let head = lines.next().into_iter().flatten();
            let mut cells: Vec<_> = head.zip(lines.next().into_iter().flatten()).collect();
            cells.sort();
            cells
        };
        if exact && old != new || !exact && table(old) != table(&new) {
            wrong.push(format!("{old}\nbecame\n{new}"));
        }
        return wrong;
    }
    let mut old = expect["json"].clone();
    let mut new: Value = serde_json::from_slice(body).unwrap();
    for value in [&mut old, &mut new] {
        if let Some(time) = value.get_mut("processing_time") {
            assert!(time.is_number());
            *time = Value::Null;
        }
    }
    if exact {
        // failures say since then whether a new photo helps
        let results = new.get_mut("results").and_then(Value::as_array_mut);
        let several: Vec<&mut Value> = results.into_iter().flatten().collect();
        for result in several {
            result.as_object_mut().unwrap().remove("retake");
        }
        if let Some(result) = new.as_object_mut() {
            result.remove("retake");
        }
    }
    if exact && old != new {
        wrong.push(format!("{old}\nbecame\n{new}"));
    } else if !exact {
        same_shape("", &old, &new, &mut wrong);
        wrong.retain(|m| !joined_with_wrong_template(m) && !deliberately_new(m));
    }
    wrong
}

#[tokio::test]
async fn old_requests_get_the_old_answers() {
    let cases = std::fs::read(root().join("fixtures/contract/cases.json")).unwrap();
    let cases: Vec<Value> = serde_json::from_slice(&cases).unwrap();
    assert_eq!(cases.len(), 130);
    let samples = root().join("fixtures/samples").canonicalize().unwrap();
    let mut failures = Vec::new();
    for case in &cases {
        let env = case["env"].as_object().unwrap();
        let config = Config::from_lookup(|name| {
            let value = env.get(name)?.as_str()?;
            Some(value.replace("$ROOT/samples", samples.to_str().unwrap()))
        });
        let response = App::new(config)
            .router()
            .oneshot(request(case))
            .await
            .unwrap();
        let (head, body) = response.into_parts();
        let body = body.collect().await.unwrap().to_bytes();
        let mut wrong = compare(case, head.status.as_u16(), &head.headers, &body);
        if let Some((_, now)) = DIFFERENT.iter().find(|(name, _)| case["name"] == *name) {
            assert_eq!(case["expect"]["status"], head.status.as_u16());
            assert!(
                !wrong.is_empty(),
                "{} is not different any more",
                case["name"]
            );
            let body = String::from_utf8_lossy(&body);
            assert!(body.contains(now), "{}: {body}", case["name"]);
            wrong.clear();
        }
        if !wrong.is_empty() {
            failures.push(format!("{}:\n  {}", case["name"], wrong.join("\n  ")));
        }
    }
    assert!(
        failures.is_empty(),
        "{} differ\n{}",
        failures.len(),
        failures.join("\n")
    );
}
