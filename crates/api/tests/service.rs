//! What the service promises beyond the old one: PDF, limits, overload, broken input.

use std::sync::Arc;

use axum::Router;
use axum::body::{Body, Bytes};
use axum::http::{Request, StatusCode};
use http_body_util::BodyExt;
use omr_api::{App, Config};
use omr_engine::Template;
use omr_engine::imaging::{Limits, decode, encode_png};
use serde_json::{Value, json};
use tower::ServiceExt;

const PHOTO: &[u8] = include_bytes!("../../../fixtures/images/v2_photo.jpg");
const BLANK: &[u8] = include_bytes!("../../../templates/tyt_v2.pdf");
const PAPER: &[u8] = include_bytes!("../../../fixtures/images/v2_blank.png");
const NEW_SHEET: &str = include_str!("../../../templates/tyt_v2.json");
const TRUTH: &str = include_str!("../../../fixtures/images/v2_photo.json");

fn service(settings: &[(&str, &str)]) -> Router {
    let get = |name: &str| {
        let found = settings.iter().find(|(known, _)| *known == name);
        found.map(|(_, value)| value.to_string())
    };
    App::new(Config::from_lookup(get)).router()
}

fn upload(parts: &[(&str, &str, &[u8])]) -> Request<Body> {
    let mut body = Vec::new();
    for (field, file, content) in parts {
        let file = match file.is_empty() {
            true => String::new(),
            false => format!("; filename=\"{file}\""),
        };
        let head =
            format!("--XX\r\nContent-Disposition: form-data; name=\"{field}\"{file}\r\n\r\n");
        body.extend_from_slice(head.as_bytes());
        body.extend_from_slice(content);
        body.extend_from_slice(b"\r\n");
    }
    body.extend_from_slice(b"--XX--\r\n");
    Request::post("/api/omr/process")
        .header("content-type", "multipart/form-data; boundary=XX")
        .header("content-length", body.len())
        .body(Body::from(body))
        .unwrap()
}

async fn send(service: &Router, request: Request<Body>) -> (StatusCode, Value) {
    let response = service.clone().oneshot(request).await.unwrap();
    let status = response.status();
    let body: Bytes = response.into_body().collect().await.unwrap().to_bytes();
    (status, serde_json::from_slice(&body).unwrap())
}

/// A PDF of the given number of pages, each showing the photo
fn pdf(pages: usize) -> Vec<u8> {
    let mut objects = vec![
        b"<</Type/Catalog/Pages 2 0 R>>".to_vec(),
        format!(
            "<</Type/Pages/Count {pages}/Kids[{}]>>",
            (0..pages)
                .map(|k| format!("{} 0 R ", k + 5))
                .collect::<String>()
        )
        .into_bytes(),
        [
            format!(
                "<</Type/XObject/Subtype/Image/Width 1080/Height 1920/ColorSpace/DeviceGray\
                 /BitsPerComponent 8/Filter/DCTDecode/Length {}>>stream\n",
                PHOTO.len()
            )
            .as_bytes(),
            PHOTO,
            b"\nendstream",
        ]
        .concat(),
        b"<</Length 32>>stream\nq 540 0 0 960 0 0 cm /Im Do Q    \nendstream".to_vec(),
    ];
    let page = "<</Type/Page/Parent 2 0 R/MediaBox[0 0 540 960]/Contents 4 0 R\
                /Resources<</XObject<</Im 3 0 R>>>>>>";
    objects.extend((0..pages).map(|_| page.as_bytes().to_vec()));
    let mut out = b"%PDF-1.4\n".to_vec();
    let mut offsets = Vec::new();
    for (k, object) in objects.iter().enumerate() {
        offsets.push(out.len());
        out.extend_from_slice(format!("{} 0 obj\n", k + 1).as_bytes());
        out.extend_from_slice(object);
        out.extend_from_slice(b"\nendobj\n");
    }
    let table = out.len();
    let count = offsets.len() + 1;
    out.extend_from_slice(format!("xref\n0 {count}\n0000000000 65535 f \n").as_bytes());
    for offset in offsets {
        out.extend_from_slice(format!("{offset:010} 00000 n \n").as_bytes());
    }
    let end = format!("trailer\n<</Size {count}/Root 1 0 R>>\nstartxref\n{table}\n%%EOF");
    out.extend_from_slice(end.as_bytes());
    out
}

/// The empty second sheet with these bubbles filled in, as PNG
fn marked(marks: &[(&str, &str)]) -> Vec<u8> {
    let mut page = decode(PAPER, &Limits::default()).unwrap().0;
    let template = Template::from_json(&serde_json::from_str(NEW_SHEET).unwrap()).unwrap();
    for (label, values) in marks {
        let mut strips = template.strips();
        let (block, strip) = strips.find(|(_, s)| s.label == *label).unwrap();
        for (value, c) in block.values.iter().zip(&strip.centres) {
            for spot in 0..if values.contains(value.as_str()) {
                441
            } else {
                0
            } {
                let (x, y) = (spot % 21 - 10, spot / 21 - 10);
                if x * x + y * y <= 100 {
                    let at = (c.y as i32 + y) as usize * page.width + (c.x as i32 + x) as usize;
                    page.data[at] = 60;
                }
            }
        }
    }
    encode_png(&page)
}

/// 5012345678, 000454 and 0123, as marks
fn number() -> Vec<(&'static str, &'static str)> {
    let labels = "phone1 phone2 phone3 phone4 phone5 phone6 phone7 phone8 phone9 phone10 \
                  kurum1 kurum2 kurum3 kurum4 kurum5 kurum6 exam1 exam2 exam3 exam4";
    let digits = "5 0 1 2 3 4 5 6 7 8 0 0 0 4 5 4 0 1 2 3";
    labels.split(' ').zip(digits.split(' ')).collect()
}

fn assert_photo_is_read(result: &Value) {
    let truth: Value = serde_json::from_str(TRUTH).unwrap();
    assert_eq!(result["status"], "success", "{}", result["message"]);
    assert_eq!(result["raw_response"], truth);
    assert_eq!(result["response"]["KurumNo"], "000454");
    assert_eq!(result["review"]["needs_review"], false);
}

#[tokio::test]
async fn photo_and_pdf_are_read_alike() {
    let service = service(&[]);
    let (status, result) = send(&service, upload(&[("image", "a.jpg", PHOTO)])).await;
    assert_eq!(status, 200);
    assert_photo_is_read(&result);

    let (_, result) = send(&service, upload(&[("image", "a.pdf", &pdf(1))])).await;
    assert_photo_is_read(&result);
    assert_eq!(result["file_name"], "a.pdf");

    let parts = [("image", "a.pdf", &pdf(2)[..]), ("image", "b.jpg", PHOTO)];
    let (_, result) = send(&service, upload(&parts)).await;
    let names: Vec<_> = result["results"]
        .as_array()
        .unwrap()
        .iter()
        .map(|r| &r["file_name"])
        .collect();
    assert_eq!(names, ["a_page1.pdf", "a_page2.pdf", "b.jpg"]);
    for result in result["results"].as_array().unwrap() {
        assert_photo_is_read(result);
    }
}

#[tokio::test]
async fn blank_sheet_is_blank_not_ambiguous() {
    let (_, result) = send(&service(&[]), upload(&[("image", "blank.pdf", BLANK)])).await;
    assert_eq!(result["status"], "success");
    let raw = result["raw_response"].as_object().unwrap();
    assert!(raw.values().all(|v| v == ""));
    assert_eq!(result["photo_warnings"], json!([]));
    assert_eq!(
        result["retake"],
        json!({"recommended": false, "reasons": []})
    );
    // empty digits of a joined field are worth a look all the same, empty answers are not
    let queue = result["review_queue"].as_array().unwrap();
    assert_eq!(queue.len(), 20);
    assert!(queue.iter().all(|l| !l.as_str().unwrap().starts_with('q')));
    assert_eq!(result["review"]["reasons"], json!(["incomplete_field"]));
}

#[tokio::test]
async fn limits() {
    let service = service(&[("OMR_MAX_IMAGES", "3"), ("OMR_MAX_BODY_MB", "1")]);
    let four = pdf(4);
    let (status, body) = send(&service, upload(&[("image", "a.pdf", &four)])).await;
    assert_eq!(
        (status.as_u16(), &body["error_code"]),
        (413, &json!("too_many_images"))
    );
    let two = pdf(2);
    let parts = [("image", "a.pdf", &two[..]), ("image", "b.pdf", &two[..])];
    let (status, body) = send(&service, upload(&parts)).await;
    assert_eq!(
        (status.as_u16(), &body["error_code"]),
        (413, &json!("too_many_images"))
    );

    let big = vec![0; 2 << 20];
    let mut request = upload(&[("image", "a.png", &big)]);
    let (status, body) = send(&service, request).await;
    assert_eq!(
        (status.as_u16(), &body["error_code"]),
        (413, &json!("payload_too_large"))
    );
    // the same without an announced length
    request = upload(&[("image", "a.png", &big)]);
    request.headers_mut().remove("content-length");
    let (status, body) = send(&service, request).await;
    assert_eq!(
        (status.as_u16(), &body["error_code"]),
        (413, &json!("payload_too_large"))
    );
    assert_eq!(body["message"], "Request too large. Maximum size is 1MB.");
}

/// Over a real connection: the refusal arrives although the client sends everything first
#[tokio::test(flavor = "multi_thread")]
async fn a_refused_upload_still_gets_an_answer() {
    use std::io::{Read, Write};
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let router = service(&[("OMR_MAX_BODY_MB", "1")]);
    tokio::spawn(async move { axum::serve(listener, router).await });
    let answer = tokio::task::spawn_blocking(move || {
        let mut stream = std::net::TcpStream::connect(address).unwrap();
        let size = 3 << 20;
        let head = format!(
            "POST /api/omr/process HTTP/1.1\r\nHost: a\r\nConnection: close\r\n\
             Content-Type: multipart/form-data; boundary=XX\r\nContent-Length: {size}\r\n\r\n"
        );
        stream.write_all(head.as_bytes()).unwrap();
        stream.write_all(&vec![0; size]).unwrap();
        let mut answer = String::new();
        stream.read_to_string(&mut answer).unwrap();
        answer
    });
    let answer = answer.await.unwrap();
    assert!(answer.starts_with("HTTP/1.1 413"), "{answer}");
    assert!(answer.contains("payload_too_large"));
}

#[tokio::test]
async fn too_many_requests_are_refused_and_the_service_recovers() {
    let service = service(&[("OMR_MAX_REQUESTS", "1"), ("OMR_TIMEOUT_SECONDS", "1")]);
    let ready = || Request::get("/api/ready").body(Body::empty()).unwrap();
    assert_eq!(send(&service, ready()).await.0, 200);

    // a client that never finishes its body holds the only place until the timeout
    let started = Arc::new(tokio::sync::Notify::new());
    let signal = started.clone();
    let never = futures_util::stream::poll_fn(move |_| {
        signal.notify_one();
        std::task::Poll::<Option<Result<Bytes, std::io::Error>>>::Pending
    });
    let mut stuck = upload(&[]);
    stuck.headers_mut().remove("content-length");
    *stuck.body_mut() = Body::from_stream(never);
    let waiting = tokio::spawn({
        let service = service.clone();
        async move { send(&service, stuck).await }
    });
    started.notified().await;

    let (status, body) = send(&service, upload(&[("image", "a.jpg", PHOTO)])).await;
    assert_eq!(
        (status.as_u16(), &body["error_code"]),
        (503, &json!("overloaded"))
    );
    assert_eq!(send(&service, ready()).await.0, 503);
    let (status, body) = waiting.await.unwrap();
    assert_eq!(
        (status.as_u16(), &body["error_code"]),
        (504, &json!("timeout"))
    );
    assert_eq!(send(&service, ready()).await.0, 200);
}

/// Cut and altered files must be refused or read, never take the service down
#[tokio::test]
async fn broken_files_do_no_harm() {
    let service = service(&[]);
    let document = pdf(1);
    let mut seed = 7u32;
    let mut random = move |below: usize| {
        seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        (seed >> 8) as usize % below
    };
    for (name, original) in [("a.jpg", PHOTO), ("a.pdf", &document[..]), ("b.pdf", BLANK)] {
        for round in 0..6 {
            let mut data = original.to_vec();
            if round % 3 == 0 {
                data.truncate(20 + random(original.len() - 20));
            } else {
                for _ in 0..1 + round * 4 {
                    let at = 8 + random(data.len() - 8);
                    data[at] = random(256) as u8;
                }
            }
            let (status, body) = send(&service, upload(&[("image", name, &data)])).await;
            assert!(status == 200 || status == 400, "{status} {body}");
            assert!(body["status"] == "success" || body["error_code"].is_string());
            assert_ne!(
                body["error_code"], "processing_failed",
                "a panic in the engine"
            );
        }
    }
    let (status, _) = send(&service, upload(&[("image", "a.jpg", PHOTO)])).await;
    assert_eq!(status, 200);
}

#[tokio::test]
async fn impossible_template_fails_the_result_not_the_service() {
    let template = json!({
        "pageDimensions": [100, 100], "bubbleDimensions": [10, 10], "fieldBlocks": {
            "Q": {"fieldType": "QTYPE_MCQ4", "origin": [90, 90], "fieldLabels": ["q1..4"],
                  "bubblesGap": 20, "labelsGap": 20}
        }
    });
    let template = template.to_string();
    let parts = [
        ("image", "a.jpg", PHOTO),
        ("template", "", template.as_bytes()),
    ];
    let (status, body) = send(&service(&[]), upload(&parts)).await;
    assert_eq!(
        (status.as_u16(), &body["error_code"]),
        (200, &json!("processing_failed"))
    );
    assert_eq!(
        body["details"],
        json!(["template: Overflowing field block 'Q'"])
    );
}

#[tokio::test]
async fn description_covers_every_route() {
    let service = service(&[]);
    let request = |path| Request::get(path).body(Body::empty()).unwrap();
    let (_, index) = send(&service, request("/")).await;
    let (_, description) = send(&service, request("/api/openapi.json")).await;
    for route in index["endpoints"].as_object().unwrap().keys() {
        let (method, path) = route.split_once(' ').unwrap();
        let found = &description["paths"][path][method.to_lowercase()];
        assert!(found["responses"]["200"].is_object(), "{route}");
    }
}

#[tokio::test]
async fn phone_page_is_served_as_html() {
    let request = Request::get("/tara").body(Body::empty()).unwrap();
    let response = service(&[]).oneshot(request).await.unwrap();
    assert_eq!(response.status(), 200);
    let kind = response.headers()["content-type"].to_str().unwrap();
    assert!(kind.starts_with("text/html"), "{kind}");
}

/// A number that must not be matched with a student says so everywhere
#[tokio::test]
async fn a_number_with_a_gap_never_looks_complete() {
    let service = service(&[]);
    let (_, good) = send(&service, upload(&[("image", "a.png", &marked(&number()))])).await;
    let field = &good["review"]["fields"]["PhoneNumber"];
    assert_eq!(good["response"]["PhoneNumber"], "5012345678");
    assert_eq!(good["response"]["KurumNo"], "000454");
    assert_eq!(
        (&field["status"], &field["usable"]),
        (&json!("ok"), &json!(true))
    );
    assert_eq!(field["digits"].as_array().unwrap().len(), 10);
    assert_eq!(good["review"]["needs_review"], false);
    assert_eq!(good["metadata"]["template"], "tyt_v2");
    let described: Value = serde_json::from_str(include_str!("../src/openapi.json")).unwrap();
    let schemas = &described["components"]["schemas"];
    let schema = &schemas["Review"]["properties"]["fields"]["additionalProperties"];
    for (answer, schema) in [
        (&good, &schemas["Reading"]),
        (
            &good["metadata"],
            &schemas["Reading"]["properties"]["metadata"],
        ),
        (field, schema),
    ] {
        for key in answer.as_object().unwrap().keys() {
            assert!(
                schema["properties"][key].is_object(),
                "{key} is not described"
            );
        }
    }

    // one digit is missing, and in the second number the next one is there twice: as long as a
    // good one
    let mut marks = number();
    marks[2].1 = "";
    marks[11].1 = "";
    marks[12].1 = "08";
    let (_, result) = send(&service, upload(&[("image", "a.png", &marked(&marks))])).await;
    let phone = &result["review"]["fields"]["PhoneNumber"];
    assert_eq!(result["response"]["PhoneNumber"], "502345678");
    assert_eq!(phone["status"], "blank_low_conf");
    assert_eq!(phone["usable"], false);
    assert_eq!(
        phone["digits"],
        json!(["5", "0", null, "2", "3", "4", "5", "6", "7", "8"])
    );
    let kurum = &result["review"]["fields"]["KurumNo"];
    assert_eq!(result["response"]["KurumNo"], "008454");
    assert_eq!(
        (&kurum["status"], &kurum["usable"]),
        (&json!("multi_marked"), &json!(false))
    );
    assert_eq!(kurum["digits"], json!(["0", null, "08", "4", "5", "4"]));
    assert_eq!(
        result["review_queue"],
        json!(["kurum2", "kurum3", "phone3"])
    );
    assert_eq!(
        result["review"]["reasons"],
        json!(["incomplete_field", "multi_marked"])
    );
    let mut request = upload(&[("image", "a.png", &marked(&marks))]);
    *request.uri_mut() = "/api/omr/process?format=csv".parse().unwrap();
    let response = service.clone().oneshot(request).await.unwrap();
    let body = response.into_body().collect().await.unwrap().to_bytes();
    let table = String::from_utf8(body.to_vec()).unwrap();
    assert!(
        table.ends_with(",true,incomplete_field;multi_marked,kurum2;kurum3;phone3,\n"),
        "{table}"
    );
}

/// What a template prints for a blank field is no digit somebody marked
#[tokio::test]
async fn blank_digits_shown_as_zeros_are_missing() {
    let mut template: Value = serde_json::from_str(NEW_SHEET).unwrap();
    template["emptyValue"] = json!("0");
    let template = template.to_string();
    let parts = [
        ("image", "a.png", PAPER),
        ("template", "", template.as_bytes()),
    ];
    let (_, result) = send(&service(&[]), upload(&parts)).await;
    let phone = &result["review"]["fields"]["PhoneNumber"];
    assert_eq!(result["response"]["PhoneNumber"], "0000000000");
    assert_eq!(
        (&phone["usable"], &phone["flag"]),
        (&json!(false), &json!("empty"))
    );
    assert_eq!(result["review"]["reasons"], json!(["incomplete_field"]));
    assert_eq!(result["metadata"]["template"], "custom");
}

/// A higher threshold sends more answers to a person, a lower one never fewer than the engine asks for
#[tokio::test]
async fn the_threshold_adds_to_the_review_queue() {
    let queue = async |threshold: &str| {
        let service = service(&[("OMR_REVIEW_THRESHOLD", threshold)]);
        let (_, result) = send(&service, upload(&[("image", "a.jpg", PHOTO)])).await;
        let queue = result["review_queue"].as_array().unwrap().len();
        assert_eq!(result["review"]["needs_review"], queue > 0, "{threshold}");
        queue
    };
    assert_eq!((queue("0").await, queue("0.25").await), (0, 0));
    assert!(queue("0.99").await > 0);
}

#[tokio::test]
async fn failures_say_whether_a_new_photo_helps() {
    let grey = encode_png(&omr_engine::imaging::Gray::filled(600, 800, 128));
    let parts = [("image", "a.png", &grey[..]), ("image", "a.png", PHOTO)];
    // the content of a picture counts, not its ending
    let (_, batch) = send(&service(&[]), upload(&parts)).await;
    let results = batch["results"].as_array().unwrap();
    assert_eq!(
        (&batch["failed"], &batch["successful"]),
        (&json!(1), &json!(1))
    );
    assert_eq!(results[0]["error_code"], "marker_not_found");
    assert_eq!(
        results[0]["retake"],
        json!({"recommended": true, "reasons": ["marker_not_found"]})
    );
    assert_eq!(results[1]["file_name"], "a_1.png");
    assert_photo_is_read(&results[1]);
}

#[tokio::test]
async fn impossible_templates_are_not_called_valid() {
    for (name, labels) in [
        ("Number", json!([])),
        ("q1", json!(["phone1..10"])),
        ("", Value::Null),
    ] {
        let mut template: Value = serde_json::from_str(NEW_SHEET).unwrap();
        template["customLabels"] = json!({name: labels});
        if name.is_empty() {
            template["customLabels"] = json!({});
            template["fieldBlocks"] = json!({});
        }
        let request = Request::post("/api/omr/validate-template")
            .header("content-type", "application/json")
            .body(Body::from(template.to_string()))
            .unwrap();
        let (_, report) = send(&service(&[]), request).await;
        assert_eq!(report["valid"], false, "{name}: {report}");
    }
}

#[tokio::test]
async fn a_folder_is_read_with_the_same_limits_as_an_upload() {
    let root = std::env::temp_dir().join(format!("omr-folder-{}", std::process::id()));
    let folder = root.join("class-a");
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::write(folder.join("template.json"), NEW_SHEET).unwrap();
    std::fs::write(folder.join("a.jpg"), PHOTO).unwrap();
    std::fs::write(folder.join("b.jpg"), b"no picture").unwrap();
    let allowed = root.to_str().unwrap().to_owned();
    let ask = async |most: &str| {
        let service = service(&[("OMR_ALLOWED_DIR", &allowed), ("OMR_MAX_IMAGES", most)]);
        let request = Request::post("/api/omr/process")
            .header("content-type", "application/json")
            .body(Body::from(r#"{"directory": "class-a"}"#))
            .unwrap();
        send(&service, request).await
    };
    let (status, batch) = ask("2").await;
    let (refused, error) = ask("1").await;
    std::fs::remove_dir_all(&root).unwrap();
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        (&batch["successful"], &batch["failed"]),
        (&json!(1), &json!(1))
    );
    assert_eq!(batch["results"][0]["metadata"]["template"], "custom");
    assert_eq!(batch["results"][1]["error_code"], "invalid_image");
    assert_eq!(refused, StatusCode::PAYLOAD_TOO_LARGE);
    assert_eq!(error["error_code"], "too_many_images");
}

/// An option that stands for no text adds nothing to a number, and a column the service adds does not
/// hide a field of the same name
#[tokio::test]
async fn odd_templates_do_not_pass_for_good_numbers() {
    let mut template: Value = serde_json::from_str(NEW_SHEET).unwrap();
    template["fieldBlocks"]["KurumNo"]["bubbleValues"] =
        json!(["", "1", "2", "3", "4", "5", "6", "7", "8", "9"]);
    template["fieldBlocks"]["KurumNo"]["direction"] = json!("vertical");
    template["fieldBlocks"]["KurumNo"]
        .as_object_mut()
        .unwrap()
        .remove("fieldType");
    template["customLabels"]["needs_review"] = template["customLabels"]["ExamNo"].take();
    template["customLabels"]
        .as_object_mut()
        .unwrap()
        .remove("ExamNo");
    let template = template.to_string();
    let sheet = marked(&number());
    let parts = [
        ("image", "a.png", &sheet[..]),
        ("template", "", template.as_bytes()),
    ];
    let (_, result) = send(&service(&[]), upload(&parts)).await;
    let kurum = &result["review"]["fields"]["KurumNo"];
    assert_eq!(result["response"]["KurumNo"], "454", "{result}");
    assert_eq!(kurum["usable"], false);
    assert_eq!(kurum["digits"], json!([null, null, null, "4", "5", "4"]));
    assert_eq!(
        result["review_queue"],
        json!(["kurum1", "kurum2", "kurum3"])
    );
    let mut request = upload(&parts);
    *request.uri_mut() = "/api/omr/process?format=csv".parse().unwrap();
    let response = service(&[]).oneshot(request).await.unwrap();
    let body = response.into_body().collect().await.unwrap().to_bytes();
    let table = String::from_utf8(body.to_vec()).unwrap();
    let head = table.lines().next().unwrap();
    assert!(head.contains(",needs_review,") && head.contains(",omr_needs_review,"));
}
