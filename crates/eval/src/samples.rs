//! The public sample sheets: many designs, few photos.

use std::collections::BTreeMap;

use omr_engine::imaging::{decode, encode_png};
use omr_engine::{Engine, Photo, Template};
use rayon::prelude::*;
use serde::Deserialize;

use crate::Result;

const ROOT: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../fixtures");

#[derive(Deserialize)]
struct Sample {
    template: String,
    marker: Option<String>,
    /// Joined fields and single ones, as the API names them
    fields: BTreeMap<String, String>,
}

/// Lines to print and how many fields were right
fn one(path: &str, sample: &Sample, overlay: bool) -> Result<(Vec<String>, usize)> {
    let load = |p: &str| std::fs::read(format!("{ROOT}/{p}"));
    let template = Template::from_json(&serde_json::from_slice(&load(&sample.template)?)?)?;
    let marker = match &sample.marker {
        Some(marker) => Some(decode(&load(marker)?, &Default::default())?.0),
        None => None,
    };
    let photo = Photo::decode(&load(path)?, 50_000_000)?;
    let Ok(sheet) = Engine::default().read(&photo, &template, marker.as_ref()) else {
        return Ok((vec![format!("{path}: sheet not found")], 0));
    };
    if overlay {
        let name = format!("outputs/sample_{}.png", path.replace('/', "_"));
        std::fs::write(name, encode_png(&sheet.annotated(&photo)))?;
    }
    let mut read: BTreeMap<&str, String> = sheet
        .fields
        .iter()
        .map(|f| (f.label.as_str(), f.value.clone()))
        .collect();
    for (name, labels) in &template.joined {
        let parts = labels.iter().filter_map(|l| read.get(l.as_str()));
        let value = parts.cloned().collect();
        read.insert(name, value);
    }
    let mut lines = Vec::new();
    for (name, want) in &sample.fields {
        let got = read.get(name.as_str()).map_or("", String::as_str);
        if got != want {
            lines.push(format!("{path} {name}: want {want:?} got {got:?}"));
        }
    }
    let right = sample.fields.len() - lines.len();
    Ok((lines, right))
}

/// Lines to print, fields that were right, fields and sheets in all
fn all(only: Option<&str>, overlay: bool) -> Result<(Vec<String>, usize, usize, usize)> {
    let text = std::fs::read(format!("{ROOT}/samples/expected.json"))?;
    let samples: BTreeMap<String, Sample> = serde_json::from_slice(&text)?;
    let samples: Vec<_> = samples
        .iter()
        .filter(|(path, _)| only.is_none_or(|o| path.contains(o)))
        .collect();
    let results: Vec<_> = samples
        .par_iter()
        .map(|(path, sample)| {
            one(path, sample, overlay).map_err(|e| crate::Error::from(format!("{path}: {e}")))
        })
        .collect::<Result<_>>()?;
    let right = results.iter().map(|(_, right)| right).sum();
    let fields = samples.iter().map(|(_, s)| s.fields.len()).sum();
    let lines = results.into_iter().flat_map(|(lines, _)| lines).collect();
    Ok((lines, right, fields, samples.len()))
}

pub fn run(only: Option<&str>, overlay: bool) -> Result<()> {
    let (lines, right, fields, sheets) = all(only, overlay)?;
    for line in lines {
        println!("{line}");
    }
    println!("{right}/{fields} fields of {sheets} sample sheets");
    Ok(())
}

#[cfg(test)]
mod tests {
    /// One small mark is still read as blank. Raise the number when that is solved, never
    /// lower it.
    #[test]
    fn samples_are_read_as_well_as_before() {
        let (wrong, right, fields, sheets) = super::all(None, false).unwrap();
        assert_eq!((fields, sheets), (1864, 33));
        assert!(right >= 1863, "{right}: {wrong:#?}");
    }
}
