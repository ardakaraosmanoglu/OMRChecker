//! Sends photos to a running API, the old one or the new one.

use serde_json::Value;

use crate::Result;

const BOUNDARY: &str = "omr-eval-7f3a9c51d2";

/// One request with the given photos; the answer's status and JSON body
pub fn process(url: &str, photos: &[&[u8]]) -> Result<(u16, Value)> {
    let mut body = Vec::new();
    for (k, photo) in photos.iter().enumerate() {
        // the name must not tell which photo it is
        let kind = if photo.starts_with(b"\x89PNG") {
            "png"
        } else {
            "jpg"
        };
        body.extend_from_slice(
            format!(
                "--{BOUNDARY}\r\nContent-Disposition: form-data; name=\"image\"; \
                 filename=\"sheet{k}.{kind}\"\r\nContent-Type: application/octet-stream\r\n\r\n"
            )
            .as_bytes(),
        );
        body.extend_from_slice(photo);
        body.extend_from_slice(b"\r\n");
    }
    body.extend_from_slice(format!("--{BOUNDARY}--\r\n").as_bytes());
    let mut response = ureq::post(format!("{url}/api/omr/process"))
        .config()
        .http_status_as_error(false)
        .build()
        .header(
            "Content-Type",
            format!("multipart/form-data; boundary={BOUNDARY}"),
        )
        .send(&body)?;
    let status = response.status().as_u16();
    let text = response
        .body_mut()
        .with_config()
        .limit(200 << 20)
        .read_to_string()?;
    Ok((status, serde_json::from_str(&text)?))
}
