//! Sheet descriptions: where every bubble is printed and what it means.
//!
//! The JSON format is the one existing clients already send; see `docs/TEMPLATES.md`.

use omr_imaging::Point;
use serde_json::{Map, Value};

#[derive(Debug, thiserror::Error, PartialEq, Eq)]
#[error("{0}")]
pub struct TemplateError(pub String);

fn err<T>(message: impl Into<String>) -> Result<T, TemplateError> {
    Err(TemplateError(message.into()))
}

/// One question or one digit column: bubbles of which normally a single one is marked
#[derive(Clone, Debug)]
pub struct Strip {
    pub label: String,
    /// Bubble centres in page coordinates
    pub centres: Vec<Point>,
}

/// A group of equally spaced strips printed together
#[derive(Clone, Debug)]
pub struct Block {
    pub name: String,
    pub bubble: (f32, f32),
    pub values: Vec<String>,
    pub empty_value: String,
    /// What the first strip always says, such as the 5 of a mobile phone number
    pub starts_with: Option<String>,
    pub strips: Vec<Strip>,
}

impl Block {
    /// Radius of the largest circle inside a bubble
    pub fn radius(&self) -> f32 {
        self.bubble.0.min(self.bubble.1) / 2.0
    }
}

/// How the sheet is found in the photo
#[derive(Clone, Debug, PartialEq)]
pub enum Locator {
    /// Square markers with a number, at known places (corners clockwise from top-left)
    Aruco(Vec<[Point; 4]>),
    /// Corners of the largest ruled box, clockwise from the top-left one
    TableFrame(Vec<Point>),
    /// The same picture near all four corners; the page ends at their centres.
    /// `width_ratio`: page width divided by marker width.
    CornerMarkers {
        width_ratio: Option<f32>,
        threshold: f32,
    },
    /// The paper itself, brighter than what lies around it
    Paper,
}

/// Changes to the whole photo before it is read
#[derive(Clone, Debug, PartialEq)]
pub enum Adjustment {
    Levels { low: f32, high: f32, gamma: f32 },
    MedianBlur { size: usize },
    GaussianBlur { sigma: f32 },
}

#[derive(Clone, Debug)]
pub struct Template {
    pub width: f32,
    pub height: f32,
    pub blocks: Vec<Block>,
    /// Fields joined from several strips, in reading order
    pub joined: Vec<(String, Vec<String>)>,
    pub locators: Vec<Locator>,
    pub adjustments: Vec<Adjustment>,
}

pub const FIELD_TYPES: [(&str, &[&str], bool); 4] = [
    (
        "QTYPE_INT",
        &["0", "1", "2", "3", "4", "5", "6", "7", "8", "9"],
        true,
    ),
    (
        "QTYPE_INT_FROM_1",
        &["1", "2", "3", "4", "5", "6", "7", "8", "9", "0"],
        true,
    ),
    ("QTYPE_MCQ4", &["A", "B", "C", "D"], false),
    ("QTYPE_MCQ5", &["A", "B", "C", "D", "E"], false),
];

/// `"q1..3"` as q1, q2, q3; a label without dots stands for itself
pub fn expand_label(label: &str) -> Result<Vec<String>, TemplateError> {
    if !label.contains('.') {
        return Ok(vec![label.to_owned()]);
    }
    let invalid = || TemplateError(format!("Invalid field label: '{label}'"));
    let (prefix, first, last) = split_range(label).ok_or_else(invalid)?;
    let first: u32 = first.parse().map_err(|_| invalid())?;
    let last: u32 = last.parse().map_err(|_| invalid())?;
    if first >= last {
        return err(format!(
            "Invalid range in fields string: '{label}', start: {first} is not less than end: {last}"
        ));
    }
    if last - first > 100_000 {
        return Err(invalid());
    }
    Ok((first..=last).map(|n| format!("{prefix}{n}")).collect())
}

/// Prefix, first and last number of `"q1..40"` (or `"q1...40"`)
pub fn split_range(label: &str) -> Option<(&str, &str, &str)> {
    let label = label.strip_suffix('\n').unwrap_or(label);
    let (left, right) = label.split_once("..")?;
    let right = right.strip_prefix('.').unwrap_or(right);
    let digits = left.len() - left.trim_end_matches(|c: char| c.is_ascii_digit()).len();
    let (prefix, first) = left.split_at(left.len() - digits);
    let number = |s: &str| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit());
    let plain = !prefix.is_empty() && !prefix.contains(|c: char| c == '.' || c.is_numeric());
    (plain && number(first) && number(right)).then_some((prefix, first, right))
}

fn expand_labels(value: Option<&Value>, what: &str) -> Result<Vec<String>, TemplateError> {
    let mut labels: Vec<String> = Vec::new();
    for item in value.and_then(Value::as_array).into_iter().flatten() {
        let item = item
            .as_str()
            .ok_or_else(|| TemplateError(format!("{what}: labels must be strings")))?;
        for label in expand_label(item)? {
            if labels.contains(&label) {
                return err(format!("{what}: '{label}' is listed twice"));
            }
            labels.push(label);
        }
    }
    Ok(labels)
}

fn number(object: &Map<String, Value>, key: &str) -> Option<f32> {
    object.get(key)?.as_f64().map(|v| v as f32)
}

fn pair(value: Option<&Value>) -> Option<(f32, f32)> {
    let list = value?.as_array()?;
    (list.len() == 2).then_some(())?;
    Some((list[0].as_f64()? as f32, list[1].as_f64()? as f32))
}

impl Template {
    pub fn from_json(json: &Value) -> Result<Self, TemplateError> {
        let missing = |key: &str| TemplateError(format!("Missing or invalid '{key}'"));
        let root = json
            .as_object()
            .ok_or_else(|| TemplateError("Template must be a JSON object".into()))?;
        let (width, height) =
            pair(root.get("pageDimensions")).ok_or_else(|| missing("pageDimensions"))?;
        if width < 1.0 || height < 1.0 {
            return Err(missing("pageDimensions"));
        }
        let bubble =
            pair(root.get("bubbleDimensions")).ok_or_else(|| missing("bubbleDimensions"))?;
        let empty = root.get("emptyValue").and_then(Value::as_str).unwrap_or("");
        let mut blocks = Vec::new();
        let definitions = root
            .get("fieldBlocks")
            .and_then(Value::as_object)
            .ok_or_else(|| missing("fieldBlocks"))?;
        let mut known: Vec<String> = Vec::new();
        for (name, definition) in definitions {
            let definition = definition
                .as_object()
                .ok_or_else(|| TemplateError(format!("Block '{name}' must be an object")))?;
            let block = parse_block(name, definition, bubble, empty)?;
            for strip in &block.strips {
                if known.contains(&strip.label) {
                    return err(format!(
                        "The field strings for field block {name} overlap with other existing fields"
                    ));
                }
                known.push(strip.label.clone());
                let half = Point::new(block.bubble.0 / 2.0, block.bubble.1 / 2.0);
                for c in &strip.centres {
                    let (a, b) = (*c - half, *c + half);
                    // half a pixel: positions are often rounded
                    if a.x < -0.5 || a.y < -0.5 || b.x > width + 0.5 || b.y > height + 0.5 {
                        return err(format!("Overflowing field block '{name}'"));
                    }
                }
            }
            blocks.push(block);
        }
        if blocks.is_empty() {
            return err("'fieldBlocks' is empty: there is nothing to read");
        }
        let mut joined = Vec::new();
        let mut used: Vec<String> = Vec::new();
        let custom = root.get("customLabels").and_then(Value::as_object);
        for (name, labels) in custom.into_iter().flatten() {
            let labels = expand_labels(Some(labels), name)?;
            if let Some(label) = labels.iter().find(|l| !known.contains(l)) {
                return err(format!("Missing field block label '{label}' from '{name}'"));
            }
            if labels.iter().any(|l| used.contains(l)) {
                return err(format!(
                    "The field strings for custom label '{name}' overlap with other existing custom labels"
                ));
            }
            // a number that is always empty, or an answer in its place, would look like a good one
            if labels.is_empty() {
                return err(format!("Custom label '{name}' has no fields"));
            }
            if known.contains(name) && labels != [name.clone()] {
                return err(format!("Custom label '{name}' is also the name of a field"));
            }
            used.extend(labels.iter().cloned());
            joined.push((name.clone(), labels));
        }
        let columns = expand_labels(root.get("outputColumns"), "outputColumns")?;
        if let Some(column) = columns
            .iter()
            .find(|c| !known.contains(c) && !joined.iter().any(|(name, _)| name == *c))
        {
            return err(format!("Output column '{column}' is not a field"));
        }
        let (mut locators, mut adjustments) = (Vec::new(), Vec::new());
        let steps = root.get("preProcessors").and_then(Value::as_array);
        for step in steps.into_iter().flatten() {
            parse_step(step, &mut locators, &mut adjustments)?;
        }
        // With markers the page ends at their centres; the paper around it was only a crop.
        if locators.iter().any(|l| *l != Locator::Paper) {
            locators.retain(|l| *l != Locator::Paper);
        }
        Ok(Self {
            width,
            height,
            blocks,
            joined,
            locators,
            adjustments,
        })
    }

    pub fn strips(&self) -> impl Iterator<Item = (&Block, &Strip)> {
        self.blocks
            .iter()
            .flat_map(|block| block.strips.iter().map(move |strip| (block, strip)))
    }

    pub fn aruco(&self) -> Option<&[[Point; 4]]> {
        self.locators.iter().find_map(|l| match l {
            Locator::Aruco(markers) => Some(markers.as_slice()),
            _ => None,
        })
    }

    /// Whether a match with the printed bubbles is needed to believe the sheet was found.
    /// Sheets with a frame or numbered markers have one known design made of circles.
    pub fn needs_grid(&self) -> bool {
        self.locators
            .iter()
            .any(|l| matches!(l, Locator::Aruco(_) | Locator::TableFrame(_)))
    }
}

fn parse_block(
    name: &str,
    definition: &Map<String, Value>,
    bubble: (f32, f32),
    empty: &str,
) -> Result<Block, TemplateError> {
    let bad = |what: &str| TemplateError(format!("Block '{name}': missing or invalid '{what}'"));
    let (values, vertical) = match definition.get("fieldType").and_then(Value::as_str) {
        Some(kind) => {
            let (_, values, vertical) = FIELD_TYPES
                .iter()
                .find(|(known, _, _)| *known == kind)
                .ok_or_else(|| bad("fieldType"))?;
            (values.iter().map(|v| v.to_string()).collect(), *vertical)
        }
        None => {
            let values = definition.get("bubbleValues").and_then(Value::as_array);
            let values: Option<Vec<String>> = values
                .ok_or_else(|| bad("bubbleValues"))?
                .iter()
                .map(|v| v.as_str().map(str::to_owned))
                .collect();
            let direction = definition.get("direction").and_then(Value::as_str);
            (
                values.ok_or_else(|| bad("bubbleValues"))?,
                direction == Some("vertical"),
            )
        }
    };
    if values.is_empty() {
        return Err(bad("bubbleValues"));
    }
    let bubble = pair(definition.get("bubbleDimensions")).unwrap_or(bubble);
    if bubble.0 < 1.0 || bubble.1 < 1.0 {
        return Err(bad("bubbleDimensions"));
    }
    let (x, y) = pair(definition.get("origin")).ok_or_else(|| bad("origin"))?;
    let along = number(definition, "bubblesGap").ok_or_else(|| bad("bubblesGap"))?;
    let across = number(definition, "labelsGap").ok_or_else(|| bad("labelsGap"))?;
    let labels = expand_labels(definition.get("fieldLabels"), name)?;
    if labels.is_empty() {
        return Err(bad("fieldLabels"));
    }
    let first = Point::new(x + bubble.0 / 2.0, y + bubble.1 / 2.0);
    let strips = labels
        .into_iter()
        .enumerate()
        .map(|(row, label)| Strip {
            label,
            centres: (0..values.len())
                .map(|k| {
                    let (a, b) = (k as f32 * along, row as f32 * across);
                    first
                        + if vertical {
                            Point::new(b, a)
                        } else {
                            Point::new(a, b)
                        }
                })
                .collect(),
        })
        .collect();
    Ok(Block {
        name: name.to_owned(),
        bubble,
        values,
        empty_value: definition
            .get("emptyValue")
            .and_then(Value::as_str)
            .unwrap_or(empty)
            .to_owned(),
        starts_with: definition
            .get("startsWith")
            .and_then(Value::as_str)
            .map(str::to_owned),
        strips,
    })
}

fn parse_step(
    step: &Value,
    locators: &mut Vec<Locator>,
    adjustments: &mut Vec<Adjustment>,
) -> Result<(), TemplateError> {
    let empty = Map::new();
    let options = step
        .get("options")
        .and_then(Value::as_object)
        .unwrap_or(&empty);
    match step.get("name").and_then(Value::as_str) {
        Some("CropOnMarkers") => {
            let mut only_photo_marker = true;
            if let Some(list) = options.get("arucoMarkers").and_then(Value::as_array) {
                let markers: Option<Vec<[Point; 4]>> = list
                    .iter()
                    .map(|entry| {
                        let v: Vec<f32> = entry
                            .as_array()?
                            .iter()
                            .map(|n| n.as_f64().map(|n| n as f32))
                            .collect::<Option<_>>()?;
                        let [x, y, w, h]: [f32; 4] = v.try_into().ok()?;
                        Some([
                            Point::new(x, y),
                            Point::new(x + w, y),
                            Point::new(x + w, y + h),
                            Point::new(x, y + h),
                        ])
                    })
                    .collect();
                locators.push(Locator::Aruco(
                    markers.ok_or_else(|| TemplateError("Invalid 'arucoMarkers'".into()))?,
                ));
                only_photo_marker = false;
            }
            if let Some(list) = options.get("tableFrame").and_then(Value::as_array) {
                let corners: Option<Vec<Point>> = list
                    .iter()
                    .map(|c| pair(Some(c)).map(|(x, y)| Point::new(x, y)))
                    .collect();
                locators.push(Locator::TableFrame(
                    corners.ok_or_else(|| TemplateError("Invalid 'tableFrame'".into()))?,
                ));
            }
            if only_photo_marker {
                locators.push(Locator::CornerMarkers {
                    width_ratio: number(options, "sheetToMarkerWidthRatio").filter(|r| *r > 0.0),
                    threshold: number(options, "min_matching_threshold").unwrap_or(0.3),
                });
            }
        }
        Some("CropPage") => locators.push(Locator::Paper),
        Some("Levels") => adjustments.push(Adjustment::Levels {
            low: number(options, "low").unwrap_or(0.0),
            high: number(options, "high").unwrap_or(1.0),
            gamma: number(options, "gamma").unwrap_or(1.0),
        }),
        Some("MedianBlur") => {
            let size = number(options, "kSize").unwrap_or(5.0) as usize;
            if size.is_multiple_of(2) || size > 99 {
                return err("MedianBlur: 'kSize' must be odd and below 100");
            }
            adjustments.push(Adjustment::MedianBlur { size });
        }
        Some("GaussianBlur") => {
            let size = pair(options.get("kSize")).map_or(3.0, |k| k.0.max(k.1));
            let sigma = number(options, "sigmaX").filter(|s| *s > 0.0);
            // the usual sigma for a kernel of this size
            let sigma = sigma.unwrap_or(0.3 * ((size - 1.0) * 0.5 - 1.0) + 0.8);
            adjustments.push(Adjustment::GaussianBlur {
                sigma: sigma.clamp(0.3, 50.0),
            });
        }
        // The printed bubbles themselves are the reference to align to.
        Some("FeatureBasedAlignment") => {}
        other => return err(format!("Unknown preProcessor {other:?}")),
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn sheet(labels: Value) -> Value {
        json!({
            "pageDimensions": [300, 400], "bubbleDimensions": [20, 20],
            "customLabels": {"Roll": ["r1..3"]},
            "fieldBlocks": {
                "Roll": {"fieldType": "QTYPE_INT", "origin": [10, 10], "fieldLabels": labels,
                         "bubblesGap": 25, "labelsGap": 30.5},
                "Q": {"fieldType": "QTYPE_MCQ4", "origin": [150, 10], "fieldLabels": ["q1..5"],
                      "bubblesGap": 25, "labelsGap": 30}
            }
        })
    }

    #[test]
    fn geometry_follows_direction() {
        let t = Template::from_json(&sheet(json!(["r1..3"]))).unwrap();
        let roll = t.blocks.iter().find(|b| b.name == "Roll").unwrap();
        assert_eq!(roll.strips[2].centres[9], Point::new(81.0, 245.0));
        let q = t.blocks.iter().find(|b| b.name == "Q").unwrap();
        assert_eq!(q.strips[1].centres[3], Point::new(235.0, 50.0));
        assert_eq!(t.joined[0].1, ["r1", "r2", "r3"]);
    }

    #[test]
    fn bad_labels_are_errors() {
        for labels in [
            json!(["r1..2"]),
            json!(["r1..3", "r2"]),
            json!(["r3..1"]),
            json!([5]),
        ] {
            assert!(
                Template::from_json(&sheet(labels.clone())).is_err(),
                "{labels}"
            );
        }
        assert!(Template::from_json(&json!([])).is_err());
        for (name, labels) in [("Roll", json!([])), ("q1", json!(["r1..3"]))] {
            let mut template = sheet(json!(["r1..3"]));
            template["customLabels"] = json!({name: labels});
            assert!(Template::from_json(&template).is_err(), "{name} {labels}");
        }
    }

    #[test]
    fn ranges() {
        assert_eq!(split_range("q1..40"), Some(("q", "1", "40")));
        assert_eq!(split_range("q1...40\n"), Some(("q", "1", "40")));
        for bad in ["q..4", "1..4", "q1.4", "q1..", "a.b", "q1..4x"] {
            assert_eq!(split_range(bad), None, "{bad}");
        }
    }
}
