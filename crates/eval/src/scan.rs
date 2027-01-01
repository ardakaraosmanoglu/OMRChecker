//! Reads a folder of photos without labels, to compare two versions of the engine and to look
//! for photos that take long. The report names photos by a hash. Identity values are only in it when
//! `OMR_SCAN_KEY` has a secret, and then as a keyed hash: two versions run with the same secret can be
//! compared, and without it ten guesses per digit lead nowhere. Throw the secret away afterwards.

use std::collections::BTreeMap;
use std::time::Instant;

use omr_engine::imaging::{Limits, decode};
use omr_engine::{Engine, Photo, Template};
use rayon::prelude::*;
use serde_json::{Map, Value, json};
use sha2::{Digest, Sha256};

use crate::Result;
use crate::accuracy::{NAMES, status_name, templates};

fn hash(data: &[u8], length: usize) -> String {
    let sum = Sha256::digest(data);
    sum[..length].iter().map(|b| format!("{b:02x}")).collect()
}

/// Reads every `of`-th photo, beginning with number `part`, in the order of their hashes
pub fn run(folder: &str, (part, of): (usize, usize), out: &str) -> Result<()> {
    let mut paths: Vec<(String, std::path::PathBuf)> = std::fs::read_dir(folder)?
        .filter_map(|entry| Some(entry.ok()?.path()))
        .filter(|path| {
            let kind = path.extension().and_then(|e| e.to_str()).unwrap_or("");
            matches!(kind.to_ascii_lowercase().as_str(), "jpg" | "jpeg" | "png")
        })
        .map(|path| (hash(path.to_string_lossy().as_bytes(), 8), path))
        .collect();
    paths.sort();
    let chosen: Vec<_> = paths.into_iter().skip(part).step_by(of.max(1)).collect();
    let templates = templates()?;
    let marker = decode(
        &std::fs::read("templates/omr_marker.jpg")?,
        &Limits::default(),
    )?
    .0;
    let known: Vec<&Template> = templates.iter().collect();
    let key = std::env::var("OMR_SCAN_KEY")
        .ok()
        .filter(|key| !key.is_empty());
    let one = |(id, path): &(String, std::path::PathBuf)| -> Result<(String, Value)> {
        let data = std::fs::read(path)?;
        let start = Instant::now();
        let Ok(photo) = Photo::decode(&data, 50_000_000) else {
            return Ok((id.clone(), json!({"template": "undecodable"})));
        };
        let read = Engine::default().read_any(&photo, &known, Some(&marker));
        let ms = (start.elapsed().as_secs_f64() * 1000.0).round();
        let Ok((k, sheet)) = read else {
            return Ok((id.clone(), json!({"template": "none", "ms": ms})));
        };
        let fields: Map<String, Value> = sheet
            .fields
            .iter()
            .map(|f| {
                let value = match f.label.starts_with('q') || f.value.is_empty() {
                    true => f.value.clone(),
                    false => key.as_ref().map_or("hidden".into(), |key| {
                        hash(format!("{key} {id} {} {}", f.label, f.value).as_bytes(), 6)
                    }),
                };
                (f.label.clone(), json!([value, status_name(f.status)]))
            })
            .collect();
        let read = json!({
            "template": NAMES[k], "ms": ms, "fields": fields, "warnings": sheet.quality.warnings(),
            "fit": [sheet.fit.0, sheet.fit.1, sheet.fit.2],
        });
        Ok((id.clone(), read))
    };
    let photos: BTreeMap<String, Value> = chosen.par_iter().map(one).collect::<Result<_>>()?;
    let found = photos.values().filter(|p| p["fields"].is_object()).count();
    println!("{found} of {} photos show a sheet", photos.len());
    std::fs::write(out, serde_json::to_vec(&photos)?)?;
    Ok(())
}
