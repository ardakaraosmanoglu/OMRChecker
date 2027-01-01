//! Checks a template before anything is read with it. Clients show these messages, so the
//! wording and the order are those of the Python service (its `jsonschema` package).

use omr_engine::split_range;
use serde_json::{Map, Value, json};
use std::sync::LazyLock;

use crate::config::Config;
use crate::python::repr;

const MAX_MESSAGES: usize = 20;

const FIELD_STRING: &str = r"^([^\.]+|[^\.\d]+\d+\.{2,3}\d+)$";

static SCHEMA: LazyLock<Value> = LazyLock::new(|| {
    serde_json::from_str(include_str!("template.schema.json")).expect("checked by a test")
});

#[derive(Debug, Default)]
pub struct Report {
    pub errors: Vec<String>,
    pub warnings: Vec<String>,
}

pub fn check_template(template: &Map<String, Value>, config: &Config) -> Report {
    let mut report = Report::default();
    let mut merged = template.clone();
    for (key, default) in [
        ("preProcessors", json!([])),
        ("customLabels", json!({})),
        ("outputColumns", json!([])),
        ("emptyValue", json!("")),
    ] {
        merged.entry(key).or_insert(default);
    }
    let mut found = Vec::new();
    validate(&Value::Object(merged), &SCHEMA, &mut Vec::new(), &mut found);
    found.sort_by(|a, b| a.0.cmp(&b.0));
    let blocks = template.get("fieldBlocks");
    if !found.is_empty() {
        report.errors = found
            .into_iter()
            .take(MAX_MESSAGES)
            .map(|(path, message)| match path.is_empty() {
                true => format!("template: {message}"),
                false => format!("{}: {message}", path.join(".")),
            })
            .collect();
        for key in ["pageDimensions", "bubbleDimensions"] {
            if !template.contains_key(key) {
                report.errors.push(format!("Missing '{key}'"));
            }
        }
        let empty = match blocks {
            None | Some(Value::Null) => true,
            Some(Value::Object(map)) => map.is_empty(),
            Some(Value::Array(list)) => list.is_empty(),
            Some(_) => false,
        };
        if empty {
            report.errors.push("Missing or empty 'fieldBlocks'".into());
        }
    }
    for (name, block) in blocks.and_then(Value::as_object).into_iter().flatten() {
        let Some(block) = block.as_object() else {
            report
                .errors
                .push(format!("Block '{name}' must be an object"));
            continue;
        };
        let custom = block.contains_key("bubbleValues") && block.contains_key("direction");
        if !block.contains_key("fieldType") && !custom {
            report.errors.push(format!(
                "Block '{name}' missing 'fieldType' or 'bubbleValues'+'direction'"
            ));
        }
        if !block.contains_key("origin") {
            report
                .errors
                .push(format!("Block '{name}' missing 'origin'"));
        }
        if !block.contains_key("fieldLabels") {
            report
                .warnings
                .push(format!("Block '{name}' missing 'fieldLabels'"));
        }
    }
    report.errors.truncate(MAX_MESSAGES);
    report.warnings.truncate(MAX_MESSAGES);

    let page = template.get("pageDimensions");
    if page.is_some_and(|page| page_pixels(page) > config.max_image_pixels as f64) {
        report.errors.push(format!(
            "pageDimensions: {} is too large; maximum is {} pixels",
            repr(page.unwrap_or(&Value::Null)),
            config.max_image_pixels
        ));
    }
    let limit = config.max_template_fields;
    let mut fields = 0;
    for block in blocks.and_then(Value::as_object).into_iter().flatten() {
        fields += count_fields(block.1.get("fieldLabels"), limit);
    }
    if fields > limit {
        report.errors.push(format!(
            "fieldBlocks: too many fields; maximum is {limit} in total"
        ));
    }
    let steps = template.get("preProcessors").and_then(Value::as_array);
    for step in steps.into_iter().flatten() {
        if step.get("name").and_then(Value::as_str) == Some("FeatureBasedAlignment") {
            let message = "FeatureBasedAlignment is not supported over the API";
            report.errors.push(message.into());
        }
    }
    report
}

fn page_pixels(page: &Value) -> f64 {
    match page.as_array().map(Vec::as_slice) {
        Some([w, h]) => match (w.as_f64(), h.as_f64()) {
            (Some(w), Some(h)) => w.max(0.0) * h.max(0.0),
            _ => 0.0,
        },
        _ => 0.0,
    }
}

/// Number of labels, without writing out the ranges; `limit + 1` when there are more
fn count_fields(labels: Option<&Value>, limit: usize) -> usize {
    let mut total = 0usize;
    let labels = labels.and_then(Value::as_array).into_iter().flatten();
    for label in labels.filter_map(Value::as_str) {
        total = total.saturating_add(match split_range(label) {
            Some((_, first, last)) => match (first.parse::<usize>(), last.parse::<usize>()) {
                (Ok(first), Ok(last)) => (last + 1).saturating_sub(first),
                _ => return limit + 1,
            },
            None => 1,
        });
        if total > limit {
            return limit + 1;
        }
    }
    total
}

fn is_field_string(text: &str) -> bool {
    (!text.is_empty() && !text.contains('.')) || split_range(text).is_some()
}

fn is_type(value: &Value, name: &str) -> bool {
    match name {
        "object" => value.is_object(),
        "array" => value.is_array(),
        "string" => value.is_string(),
        "boolean" => value.is_boolean(),
        "number" => value.is_number(),
        "integer" => value.as_f64().is_some_and(|v| v.fract() == 0.0),
        _ => false,
    }
}

type Found = Vec<(Vec<String>, String)>;

fn is_valid(value: &Value, schema: &Value) -> bool {
    let mut found = Vec::new();
    validate(value, schema, &mut Vec::new(), &mut found);
    found.is_empty()
}

/// The part of JSON Schema that `template.schema.json` uses
fn validate(value: &Value, schema: &Value, path: &mut Vec<String>, found: &mut Found) {
    let Some(schema) = schema.as_object() else {
        return;
    };
    let list = |key: &str| {
        schema
            .get(key)
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
    };
    let mut report = |path: &[String], message: String| found.push((path.to_vec(), message));

    if let Some(name) = schema.get("type").and_then(Value::as_str)
        && !is_type(value, name)
    {
        report(path, format!("{} is not of type '{name}'", repr(value)));
    }
    if let Some(allowed) = schema.get("enum")
        && !list("enum").any(|v| v == value)
    {
        report(
            path,
            format!("{} is not one of {}", repr(value), repr(allowed)),
        );
    }
    if schema.get("const").is_some_and(|v| v != value) {
        report(path, format!("{} was expected", repr(&schema["const"])));
    }
    if let Some(number) = value.as_f64() {
        if let Some(low) = schema.get("minimum")
            && low.as_f64().is_some_and(|low| number < low)
        {
            report(path, format!("{value} is less than the minimum of {low}"));
        }
        if let Some(high) = schema.get("maximum")
            && high.as_f64().is_some_and(|high| number > high)
        {
            report(
                path,
                format!("{value} is greater than the maximum of {high}"),
            );
        }
    }
    if schema.get("format").is_some() && value.as_str().is_some_and(|s| !is_field_string(s)) {
        report(
            path,
            format!(
                "{} does not match {}",
                repr(value),
                repr(&json!(FIELD_STRING))
            ),
        );
    }
    if let Some(items) = value.as_array() {
        let size = |key: &str| schema.get(key).and_then(Value::as_u64).map(|n| n as usize);
        if size("minItems").is_some_and(|n| items.len() < n) {
            report(path, format!("{} is too short", repr(value)));
        }
        if size("maxItems").is_some_and(|n| items.len() > n) {
            report(path, format!("{} is too long", repr(value)));
        }
        if schema.contains_key("uniqueItems")
            && (1..items.len()).any(|k| items[..k].contains(&items[k]))
        {
            report(path, format!("{} has non-unique elements", repr(value)));
        }
        for (k, item) in items.iter().enumerate() {
            let rule = schema
                .get("items")
                .or_else(|| schema.get("prefixItems")?.get(k));
            if let Some(rule) = rule {
                path.push(k.to_string());
                validate(item, rule, path, found);
                path.pop();
            }
        }
    }
    for part in list("allOf") {
        if part
            .get("if")
            .is_none_or(|condition| is_valid(value, condition))
        {
            validate(value, part.get("then").unwrap_or(part), path, found);
        }
    }
    if let Some(object) = value.as_object() {
        for key in list("required").filter_map(Value::as_str) {
            if !object.contains_key(key) {
                found.push((path.clone(), format!("'{key}' is a required property")));
            }
        }
        let known = schema.get("properties").and_then(Value::as_object);
        let others = schema.get("additionalProperties");
        let mut extra = Vec::new();
        for (key, item) in object {
            match (known.and_then(|k| k.get(key)), others) {
                (Some(rule), _) | (None, Some(rule @ Value::Object(_))) => {
                    path.push(key.clone());
                    validate(item, rule, path, found);
                    path.pop();
                }
                (None, Some(Value::Bool(false))) => extra.push(repr(&json!(key))),
                _ => {}
            }
        }
        if !extra.is_empty() {
            let verb = if extra.len() == 1 { "was" } else { "were" };
            let names = extra.join(", ");
            let message =
                format!("Additional properties are not allowed ({names} {verb} unexpected)");
            found.push((path.clone(), message));
        }
    }
    if schema.contains_key("oneOf") {
        let mut valid: Vec<&Value> = list("oneOf").filter(|s| is_valid(value, s)).collect();
        if valid.is_empty() {
            let message = "is not valid under any of the given schemas";
            found.push((path.clone(), format!("{} {message}", repr(value))));
        } else if valid.len() > 1 {
            valid.rotate_left(1);
            let schemas: Vec<String> = valid.into_iter().map(repr).collect();
            let message = format!(
                "{} is valid under each of {}",
                repr(value),
                schemas.join(", ")
            );
            found.push((path.clone(), message));
        }
    }
}
