//! Directory mode: reads a folder on the server that holds a template and pictures.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use axum::http::StatusCode;
use omr_engine::Template;
use omr_engine::imaging::{Gray, Limits, decode};
use serde_json::{Map, Value};

use crate::error::ApiError;
use crate::jobs::{Item, Source};
use crate::results::{self, CUSTOM, Design, Extras};
use crate::{App, upload};

struct Folder {
    items: Vec<Item>,
    source: Map<String, Value>,
    marker: Option<Gray>,
}

fn flag(options: &Map<String, Value>, name: &str) -> Result<bool, ApiError> {
    match options.get(name) {
        None | Some(Value::Null) => Ok(false),
        Some(Value::Bool(value)) => Ok(*value),
        Some(Value::String(text)) => upload::parse_flag(text, name),
        Some(other) => upload::parse_flag(&other.to_string(), name),
    }
}

/// The folder a client named, which must lie inside `root` after all links are followed
fn resolve(root: &Path, wanted: Option<&Value>) -> Result<PathBuf, ApiError> {
    let text = wanted.and_then(Value::as_str).unwrap_or_default();
    if text.trim().is_empty() {
        return Err(ApiError::bad(
            "invalid_parameter",
            "'directory' must be a string",
        ));
    }
    if text.contains('\0') {
        return Err(ApiError::bad("invalid_parameter", "Invalid directory path"));
    }
    let outside = || {
        ApiError::new(
            StatusCode::FORBIDDEN,
            "directory_not_allowed",
            "Directory is outside the allowed root",
        )
    };
    let missing = || {
        ApiError::new(
            StatusCode::NOT_FOUND,
            "directory_not_found",
            "Directory not found",
        )
    };
    let root = root.canonicalize().map_err(|_| missing())?;
    let path = root.join(text);
    let Ok(real) = path.canonicalize() else {
        // It does not exist: say so only about places inside the root
        let mut plain = PathBuf::new();
        for part in path.components() {
            match part {
                std::path::Component::ParentDir => {
                    plain.pop();
                }
                part => plain.push(part),
            }
        }
        return Err(if plain.starts_with(&root) {
            missing()
        } else {
            outside()
        });
    };
    if !real.starts_with(&root) {
        return Err(outside());
    }
    if !real.is_dir() {
        return Err(missing());
    }
    Ok(real)
}

fn open(root: &Path, directory: &Path, max_pixels: usize) -> Result<Folder, ApiError> {
    let invalid = |message: &str| ApiError::bad("invalid_directory", message);
    let Ok(template) = std::fs::read(directory.join("template.json")) else {
        return Err(invalid(
            "Template file not found in directory: template.json",
        ));
    };
    let source = upload::parse_object(&template, "template")?;
    let entries = std::fs::read_dir(directory).map_err(|_| invalid("Directory cannot be read"))?;
    let mut items: Vec<Item> = entries
        .filter_map(|entry| {
            let path = entry.ok()?.path();
            let name = path.file_name()?.to_str()?.to_owned();
            let extension = path.extension()?.to_str()?.to_ascii_lowercase();
            let image = matches!(extension.as_str(), "png" | "jpg" | "jpeg");
            let wanted = image && !name.to_lowercase().contains("marker") && path.is_file();
            wanted.then_some(Item {
                name,
                source: Source::File(path),
            })
        })
        .collect();
    if items.is_empty() {
        return Err(invalid("No image files found in directory"));
    }
    items.sort_by(|a, b| a.name.cmp(&b.name));
    // the folder's own marker first, then the one its template names
    let named = source
        .get("preProcessors")
        .and_then(Value::as_array)
        .into_iter()
        .flatten();
    let named = named.filter_map(|step| step.get("options")?.get("relativePath")?.as_str());
    let root = root
        .canonicalize()
        .map_err(|_| invalid("Directory cannot be read"))?;
    let marker = std::iter::once("omr_marker.jpg")
        .chain(named)
        .find_map(|name| {
            let path = directory.join(name).canonicalize().ok()?;
            let data = path
                .starts_with(&root)
                .then(|| std::fs::read(path).ok())??;
            let limits = Limits {
                max_pixels,
                ..Limits::default()
            };
            Some(decode(&data, &limits).ok()?.0)
        });
    Ok(Folder {
        items,
        source,
        marker,
    })
}

impl App {
    pub(crate) async fn read_directory(
        &self,
        options: Map<String, Value>,
    ) -> Result<Value, ApiError> {
        if !options.contains_key("directory") {
            return Err(ApiError::bad(
                "missing_directory",
                "No directory path provided",
            ));
        }
        let config = &self.0.config;
        let Some(root) = config.allowed_dir.clone() else {
            return Err(ApiError::new(
                StatusCode::FORBIDDEN,
                "directory_mode_disabled",
                "Directory mode is disabled. Upload files as multipart/form-data.",
            ));
        };
        let max_pixels = config.max_image_pixels;
        let folder = self.blocking(move || {
            let directory = resolve(&root, options.get("directory"))?;
            let image = flag(&options, "include_image")?;
            flag(&options, "auto_align")?;
            Ok((open(&root, &directory, max_pixels)?, image))
        });
        let (folder, image) = folder.await?;
        if folder.items.len() > config.max_images {
            return Err(upload::too_many_images(config.max_images));
        }
        let json = self.checked_template(folder.source)?;
        let template = match Template::from_json(&json) {
            Ok(template) => template,
            Err(error) => return Ok(self.unusable(&folder.items, &error.to_string())),
        };
        let source = json.as_object().cloned().unwrap_or_default();
        let extras = Extras {
            image,
            aligned: false,
        };
        let results = self
            .read_items(
                folder.items,
                Arc::new(vec![Design {
                    name: CUSTOM,
                    template,
                    source,
                }]),
                folder.marker,
                extras,
            )
            .await?;
        Ok(results::batch(results))
    }
}
