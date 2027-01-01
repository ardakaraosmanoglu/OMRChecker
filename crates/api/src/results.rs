//! Turns readings into the JSON and CSV clients know.

use std::collections::HashMap;

use base64::Engine as _;
use omr_engine::imaging::encode_png;
use omr_engine::{Field, Photo, Sheet, Status, Template};
use serde_json::{Map, Value, json};

use crate::python::repr;

/// Why a sheet has no answers
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Failure {
    SheetNotFound,
    Undecodable,
    Internal,
}

impl Failure {
    fn code_and_message(self) -> (&'static str, &'static str) {
        match self {
            Self::SheetNotFound => ("marker_not_found", "Sheet not found in image"),
            Self::Undecodable => ("invalid_image", "Image could not be decoded"),
            Self::Internal => ("processing_failed", "Image could not be processed"),
        }
    }
}

pub fn failed(file_name: &str, failure: Failure, threshold: f64) -> Value {
    let (code, message) = failure.code_and_message();
    let mut reasons = vec!["processing_error"];
    if failure != Failure::Internal {
        reasons.push(code);
    }
    json!({
        "status": "error", "file_name": file_name, "error_code": code, "message": message,
        "review": {
            "needs_review": true, "reasons": reasons, "threshold": threshold,
            "confidence": null, "fields": {},
        },
        // a fault of the service is no fault of the photo
        "retake": {
            "recommended": failure != Failure::Internal,
            "reasons": if failure == Failure::Internal { vec![] } else { vec![code] },
        },
    })
}

fn rounded(value: f32, digits: i32) -> f64 {
    let scale = 10f64.powi(digits);
    (value as f64 * scale).round() / scale
}

fn png(image: &omr_engine::imaging::Gray) -> Value {
    json!(base64::engine::general_purpose::STANDARD.encode(encode_png(image)))
}

#[derive(Clone, Copy, Debug, Default)]
pub struct Extras {
    /// The page with a box around every bubble
    pub image: bool,
    /// The bare straightened page, and where the blocks are on it
    pub aligned: bool,
}

/// A template, the JSON it came from, and the name clients know it by
pub struct Design {
    pub name: &'static str,
    pub template: Template,
    pub source: Map<String, Value>,
}

/// Name of a template that came with the request or lies in a folder
pub const CUSTOM: &str = "custom";

/// With more than this share of the fields in doubt a new photo is less work than checking them
const RETAKE_SHARE: f64 = 0.15;

/// Whether a field adds nothing to a number: no bubble is marked, whatever the template shows for
/// a blank field, or the marked one stands for an empty text
fn is_blank(field: &Field) -> bool {
    let mut marked = field.bubbles.iter().filter(|b| b.reading.marked);
    marked.all(|b| b.value.trim().is_empty())
}

/// Whether a person has to look at a field for what was read
fn is_unsure(field: &Field, threshold: f64) -> bool {
    field.status != Status::Ok || f64::from(field.confidence) < threshold
}

pub fn read(
    file_name: &str,
    (photo, sheet): (&Photo, &Sheet),
    design: &Design,
    extras: Extras,
    threshold: f64,
) -> Value {
    let template = &design.template;
    let fields: HashMap<&str, &Field> =
        sheet.fields.iter().map(|f| (f.label.as_str(), f)).collect();
    let mut response = Map::new();
    let mut reviewed = Map::new();
    let mut reasons = std::collections::BTreeSet::new();
    let mut in_group = std::collections::HashSet::new();
    let groups = template.joined.iter().map(|(name, labels)| {
        let parts: Vec<&Field> = labels.iter().map(|l| fields[l.as_str()]).collect();
        in_group.extend(labels.iter().map(String::as_str));
        (name.as_str(), parts, true)
    });
    let groups: Vec<_> = groups.collect();
    let singles = sheet
        .fields
        .iter()
        .filter(|f| !in_group.contains(f.label.as_str()))
        .map(|f| (f.label.as_str(), vec![f], false));
    for (name, parts, joined) in groups.into_iter().chain(singles) {
        let value: String = parts.iter().map(|f| f.value.as_str()).collect();
        let review = review(&value, &parts, joined, threshold, &mut reasons);
        reviewed.insert(name.into(), review);
        response.insert(name.into(), json!(value));
    }

    let multi = sheet.fields.iter().any(|f| f.status == Status::MultiMarked);
    // a digit that is missing in a number has to be looked for, however blank it is
    let is_missing = |f: &Field| in_group.contains(f.label.as_str()) && is_blank(f);
    let queue: Vec<&str> = (sheet.fields.iter())
        .filter(|f| is_unsure(f, threshold) || is_missing(f))
        .map(|f| f.label.as_str())
        .collect();
    let doubtful = sheet.fields.iter().filter(|f| {
        // several marks are the student's doing: a new photo shows them again
        is_unsure(f, threshold) && f.status != Status::MultiMarked
    });
    let warnings = sheet.quality.warnings();
    let mut retake: Vec<Value> = warnings.iter().map(|w| json!(w)).collect();
    if doubtful.count() as f64 > RETAKE_SHARE * sheet.fields.len() as f64 {
        retake.push(json!("many_uncertain"));
    }
    let mut result = json!({
        "status": "success",
        "file_name": file_name,
        "response": response,
        "raw_response": sheet.fields.iter()
            .map(|f| (f.label.clone(), json!(f.value))).collect::<Map<_, _>>(),
        "metadata": {
            "multi_marked": multi,
            "multi_marked_count": multi as u8,
            "multi_roll": false,
            "image_dimensions": [photo.size.1, photo.size.0],
            "template": design.name,
        },
        "field_confidence": sheet.fields.iter()
            .map(|f| (f.label.clone(), confidence(f))).collect::<Map<_, _>>(),
        "photo_warnings": warnings,
        "retake": {"recommended": !retake.is_empty(), "reasons": retake},
        "review_queue": queue,
        "review": {
            "needs_review": !reasons.is_empty(),
            "reasons": reasons,
            "threshold": threshold,
            "confidence": null,
            "fields": reviewed,
        },
    });
    if extras.image {
        result["processed_image"] = png(&sheet.annotated(photo));
    }
    if extras.aligned {
        result["aligned_image"] = png(&sheet.straightened(photo));
        result["field_blocks"] = design
            .source
            .get("fieldBlocks")
            .cloned()
            .unwrap_or_default();
    }
    result
}

fn confidence(field: &Field) -> Value {
    let bubbles = field.bubbles.iter().map(|b| {
        json!({
            "value": b.value,
            "intensity": rounded(b.reading.intensity, 2),
            "marked": b.reading.marked,
            "confidence": rounded(b.reading.confidence, 3),
        })
    });
    json!({
        "confidence": rounded(field.confidence, 3),
        "status": field.status,
        "bubbles": bubbles.collect::<Vec<_>>(),
    })
}

/// Worst first: a digit that was not decided must not hide behind one that is only unsure
fn severity(status: Status) -> usize {
    match status {
        Status::Ambiguous => 0,
        Status::MultiMarked => 1,
        Status::LowConfidence => 2,
        Status::BlankLowConf => 3,
        Status::Ok => 4,
    }
}

fn review(
    value: &str,
    parts: &[&Field],
    joined: bool,
    threshold: f64,
    reasons: &mut std::collections::BTreeSet<&'static str>,
) -> Value {
    let multi = parts.iter().any(|f| f.status == Status::MultiMarked);
    let withheld = |f: &Field| f.status == Status::Ambiguous;
    let empty = parts.iter().any(|f| is_blank(f) || withheld(f));
    let low = (parts.iter()).any(|f| f.status != Status::MultiMarked && is_unsure(f, threshold));
    let mut flags = Vec::new();
    for (raised, flag) in [
        (multi, "multi_marked"),
        (empty, "empty"),
        (low, "low_confidence"),
    ] {
        if raised {
            flags.push(flag);
        }
    }
    if multi {
        reasons.insert("multi_marked");
    }
    if low {
        reasons.insert("low_confidence");
    }
    // a question may be left blank; a missing digit is most likely a failed read
    if empty && joined {
        reasons.insert("incomplete_field");
    }
    let most_severe = ["multi_marked", "low_confidence", "empty"];
    let flag = most_severe.into_iter().find(|f| flags.contains(f));
    let confidence = parts.iter().map(|f| f.confidence).fold(1.0, f32::min);
    let status = parts.iter().map(|f| f.status).min_by_key(|s| severity(*s));
    let mut status = status.unwrap_or(Status::Ok);
    if joined && empty && status == Status::Ok {
        status = Status::BlankLowConf;
    }
    let mut result = json!({
        "value": value,
        "flag": flag.unwrap_or("ok"),
        "flags": flags,
        "confidence": rounded(confidence, 3),
        "status": status,
    });
    if joined {
        // one entry per printed place: in `value` a missing digit moves the ones after it
        let digits = parts.iter().map(|f| match f.status {
            Status::Ambiguous => Value::Null,
            _ if is_blank(f) => Value::Null,
            _ => json!(f.value),
        });
        result["digits"] = digits.collect();
        result["usable"] = json!(flag.is_none() && !parts.is_empty());
    }
    result
}

/// Several results under one roof
pub fn batch(results: Vec<Value>) -> Value {
    let failed = results.iter().filter(|r| r["status"] == "error").count();
    let queue: Vec<Value> = results
        .iter()
        .filter(|r| r["review"]["needs_review"] == true)
        .map(|r| json!({"file_name": r["file_name"], "reasons": r["review"]["reasons"]}))
        .collect();
    json!({
        "status": "success",
        "total": results.len(),
        "successful": results.len() - failed,
        "failed": failed,
        "review_count": queue.len(),
        "review_queue": queue,
        "results": results,
    })
}

/// One row per sheet. A single result has a column per field; a bulk one keeps the columns
/// it always had, with whole objects in the cells.
pub fn csv(result: &Value) -> String {
    if let Some(results) = result["results"].as_array() {
        let ok = [
            "status",
            "file_name",
            "response",
            "raw_response",
            "metadata",
            "field_confidence",
            "review_queue",
            "processed_image",
            "review",
            "photo_warnings",
            "retake",
        ];
        let error = [
            "status",
            "file_name",
            "message",
            "error_code",
            "review",
            "retake",
        ];
        let mut columns: Vec<&str> = Vec::new();
        for item in results {
            let names = if item["status"] == "error" {
                &error[..]
            } else {
                &ok[..]
            };
            for name in names {
                if item.get(name).is_some() && !columns.contains(name) {
                    columns.push(name);
                }
            }
        }
        let rows = results.iter().map(|item| {
            let cell = |name: &&str| item.get(name).map(plain).unwrap_or_default();
            columns.iter().map(cell).collect()
        });
        return table(columns.iter().map(|c| c.to_string()).collect(), rows);
    }
    let mut fields: Vec<(&String, &Value)> = result["response"]
        .as_object()
        .into_iter()
        .flatten()
        .collect();
    fields.sort_by_key(|(name, _)| natural(name));
    let head = ["file_name", "status"];
    // the table shows only values: what must not be used without a look is said at its end
    let review = &result["review"];
    let list = |items: &mut dyn Iterator<Item = &str>| items.collect::<Vec<_>>().join(";");
    let words = |v: &Value| list(&mut v.as_array().into_iter().flatten().filter_map(Value::as_str));
    let tail = [
        ("needs_review", review["needs_review"].to_string()),
        ("review_reasons", words(&review["reasons"])),
        ("review_fields", words(&result["review_queue"])),
        ("retake_reasons", words(&result["retake"]["reasons"])),
    ];
    // a template may have a field of that name: it keeps it
    let own = |name: &str| match fields.iter().any(|f| f.0 == name) {
        true => format!("omr_{name}"),
        false => name.to_owned(),
    };
    let columns = head
        .iter()
        .map(|c| c.to_string())
        .chain(fields.iter().map(|f| f.0.clone()))
        .chain(tail.iter().map(|(name, _)| own(name)));
    let row = head
        .iter()
        .map(|c| plain(&result[*c]))
        .chain(fields.iter().map(|f| plain(f.1)))
        .chain(tail.iter().map(|(_, text)| text.clone()));
    let row = row.collect();
    table(columns.collect(), std::iter::once(row))
}

/// Orders q2 before q10
fn natural(name: &str) -> (&str, u64) {
    let prefix = name.trim_end_matches(|c: char| c.is_ascii_digit());
    (prefix, name[prefix.len()..].parse().unwrap_or(0))
}

fn plain(value: &Value) -> String {
    value.as_str().map_or_else(|| repr(value), str::to_owned)
}

fn table(columns: Vec<String>, rows: impl Iterator<Item = Vec<String>>) -> String {
    let mut out = String::new();
    for row in std::iter::once(columns).chain(rows) {
        let cells: Vec<String> = row
            .into_iter()
            .map(|cell| match cell.contains([',', '"', '\n', '\r']) {
                true => format!("\"{}\"", cell.replace('"', "\"\"")),
                false => cell,
            })
            .collect();
        out.push_str(&cells.join(","));
        out.push('\n');
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn csv_of_one_sheet() {
        let result = json!({
            "status": "success", "file_name": "a.png",
            "response": {"q10": "A", "q2": "", "Roll": "007", "q1": "x,\"y"},
            "review": {"needs_review": true, "reasons": ["low_confidence", "multi_marked"]},
            "review_queue": ["q1", "q10"], "retake": {"recommended": false, "reasons": []},
        });
        assert_eq!(
            csv(&result),
            "file_name,status,Roll,q1,q2,q10,needs_review,review_reasons,review_fields,\
             retake_reasons\na.png,success,007,\"x,\"\"y\",,A,true,\
             low_confidence;multi_marked,q1;q10,\n"
        );
    }
}
