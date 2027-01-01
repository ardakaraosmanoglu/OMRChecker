//! What a client sent: form parts, options, and files checked before they are decoded.

use std::collections::HashSet;

use axum::body::Bytes;
use axum::extract::multipart::{Multipart, MultipartError};
use axum::http::StatusCode;
use omr_engine::imaging::{DecodeError, Format, Limits, dimensions};
use serde_json::{Map, Value};
use unicode_normalization::UnicodeNormalization;

use crate::error::ApiError;

#[derive(Default)]
pub struct Form {
    /// Field name, file name, content
    files: Vec<(String, String, Bytes)>,
    fields: Vec<(String, Bytes)>,
}

impl Form {
    pub async fn read(mut parts: Multipart, max_body_mb: usize) -> Result<Self, ApiError> {
        let failed = |error: MultipartError| match error.status() {
            StatusCode::PAYLOAD_TOO_LARGE => too_large(max_body_mb),
            _ => ApiError::bad("bad_request", "Malformed multipart/form-data body"),
        };
        let mut form = Self::default();
        while let Some(part) = parts.next_field().await.map_err(failed)? {
            let name = part.name().unwrap_or_default().to_owned();
            let file_name = part.file_name().map(str::to_owned);
            let content = part.bytes().await.map_err(failed)?;
            match file_name {
                Some(file_name) => form.files.push((name, file_name, content)),
                None => form.fields.push((name, content)),
            }
        }
        Ok(form)
    }

    pub fn files(&self, name: &str) -> impl Iterator<Item = (&str, &Bytes)> {
        self.files
            .iter()
            .filter(move |(field, ..)| field == name)
            .map(|(_, file, content)| (file.as_str(), content))
    }

    /// The first file under this name; an empty file input of a web form has no file name
    pub fn file(&self, name: &str) -> Option<(&str, &Bytes)> {
        self.files(name).next().filter(|(file, _)| !file.is_empty())
    }

    pub fn field(&self, name: &str) -> Option<&[u8]> {
        let found = self.fields.iter().find(|(field, _)| field == name);
        found.map(|(_, content)| content.as_ref())
    }

    /// A JSON object sent as a file or as a form field
    pub fn json(&self, name: &str) -> Result<Option<Map<String, Value>>, ApiError> {
        let content = self.file(name).map(|(_, content)| content.as_ref());
        let content = content.or_else(|| self.field(name));
        content
            .map(|content| parse_object(content, name))
            .transpose()
    }

    pub fn flag(&self, name: &str) -> Result<bool, ApiError> {
        match self.field(name) {
            Some(text) => parse_flag(&String::from_utf8_lossy(text), name),
            None => Ok(false),
        }
    }
}

pub fn too_large(max_body_mb: usize) -> ApiError {
    ApiError::new(
        StatusCode::PAYLOAD_TOO_LARGE,
        "payload_too_large",
        format!("Request too large. Maximum size is {max_body_mb}MB."),
    )
}

pub fn parse_object(content: &[u8], what: &str) -> Result<Map<String, Value>, ApiError> {
    if content.trim_ascii().is_empty() {
        return Err(ApiError::bad("empty_file", format!("{what} is empty")));
    }
    let content = content.strip_prefix(b"\xef\xbb\xbf").unwrap_or(content);
    match serde_json::from_slice(content) {
        Ok(Value::Object(object)) => Ok(object),
        Ok(_) => Err(ApiError::bad(
            "invalid_json",
            format!("{what} must be a JSON object"),
        )),
        Err(_) => Err(ApiError::bad(
            "invalid_json",
            format!("{what} is not valid JSON"),
        )),
    }
}

pub fn parse_flag(text: &str, name: &str) -> Result<bool, ApiError> {
    match text.trim().to_lowercase().as_str() {
        "true" | "1" | "yes" | "on" => Ok(true),
        "false" | "0" | "no" | "off" | "" => Ok(false),
        _ => Err(ApiError::bad(
            "invalid_parameter",
            format!("'{name}' must be a boolean (true/false)"),
        )),
    }
}

/// Checks name, size and header of an uploaded picture; returns its format and a name
/// that is safe to use anywhere
pub fn check_image(
    file_name: &str,
    content: &[u8],
    what: &str,
    max_pixels: usize,
) -> Result<(Format, String), ApiError> {
    let invalid = |message: String| ApiError::bad("invalid_image", message);
    if file_name.is_empty() {
        return Err(invalid(format!("Uploaded {what} has no file name")));
    }
    let extension = file_name.rsplit_once('.').map(|(_, e)| e.to_lowercase());
    let extension = extension.unwrap_or_default();
    let pdf = extension == "pdf" && what == "image";
    if !pdf && !matches!(extension.as_str(), "png" | "jpg" | "jpeg") {
        // the wording is older than PDF support and clients may compare it
        return Err(ApiError::bad(
            "invalid_file_type",
            format!("Invalid {what} file type. Allowed: png, jpg, jpeg"),
        ));
    }
    if content.is_empty() {
        let message = format!("Uploaded {what} is empty");
        return Err(ApiError::bad("empty_file", message));
    }
    let format = match Format::of(content) {
        Some(format) if pdf == (format == Format::Pdf) => format,
        _ if pdf => return Err(invalid(format!("Uploaded {what} is not a valid PDF file"))),
        _ => {
            let message = format!("Uploaded {what} is not a valid PNG/JPEG image");
            return Err(invalid(message));
        }
    };
    if !pdf {
        let limits = Limits {
            max_pixels,
            ..Limits::default()
        };
        dimensions(content, &limits).map_err(|error| decode_error(error, what))?;
    }
    let safe = secure_file_name(file_name);
    Ok((
        format,
        if safe.contains('.') {
            safe
        } else {
            format!("image.{extension}")
        },
    ))
}

pub fn decode_error(error: DecodeError, what: &str) -> ApiError {
    let message = match error {
        DecodeError::TooLarge {
            width,
            height,
            limit,
        } => format!("Uploaded {what} is too large ({width}x{height}); maximum is {limit} pixels"),
        DecodeError::TooManyPages { limit, .. } => return too_many_images(limit),
        _ => format!("Uploaded {what} is corrupt and cannot be decoded"),
    };
    ApiError::bad("invalid_image", message)
}

pub fn too_many_images(limit: usize) -> ApiError {
    ApiError::new(
        StatusCode::PAYLOAD_TOO_LARGE,
        "too_many_images",
        format!("Too many images. Maximum per request is {limit}."),
    )
}

/// Werkzeug's `secure_filename`, which named the results so far
fn secure_file_name(name: &str) -> String {
    let ascii: String = name.nfkd().filter(char::is_ascii).collect();
    let words: Vec<&str> = ascii
        .split(|c: char| c == '/' || c.is_ascii_whitespace())
        .filter(|word| !word.is_empty())
        .collect();
    let mut name = words.join("_");
    name.retain(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '.' | '-'));
    name.trim_matches(['.', '_']).to_owned()
}

/// Numbers repeated names, so that every result can be told apart
pub fn unique_names(names: Vec<String>) -> Vec<String> {
    let mut used = HashSet::new();
    names
        .into_iter()
        .map(|name| {
            let (stem, extension) = name.rsplit_once('.').unwrap_or((&name, ""));
            let mut candidate = name.clone();
            let mut count = 0;
            while !used.insert(candidate.clone()) {
                count += 1;
                candidate = format!("{stem}_{count}.{extension}");
            }
            candidate
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_are_safe_and_unique() {
        assert_eq!(secure_file_name("../../ö b.png"), "o_b.png");
        assert_eq!(secure_file_name("My cool movie.mov"), "My_cool_movie.mov");
        assert_eq!(secure_file_name(".._"), "");
        let names = ["a.png", "a_1.png", "a.png", "a.png"].map(str::to_owned);
        assert_eq!(
            unique_names(names.to_vec()),
            ["a.png", "a_1.png", "a_2.png", "a_3.png"]
        );
    }
}
