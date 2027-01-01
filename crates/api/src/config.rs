//! Settings from the environment. Bad values fall back to the default, as they always did.

use std::net::Ipv6Addr;
use std::path::PathBuf;
use std::time::Duration;

#[derive(Clone, Debug)]
pub struct Config {
    /// `*`, or origins exactly as browsers send them; empty: no CORS headers
    pub cors_origins: Vec<String>,
    /// Root of directory mode; `None` turns it off
    pub allowed_dir: Option<PathBuf>,
    /// Images and PDF pages in one request
    pub max_images: usize,
    pub max_image_pixels: usize,
    pub max_template_fields: usize,
    pub max_body_bytes: usize,
    pub review_threshold: f64,
    /// Sheets read at the same time, over all requests
    pub workers: usize,
    /// Requests held at the same time, being read or waiting; more are answered with 503
    pub max_requests: usize,
    pub timeout: Duration,
}

impl Config {
    pub fn from_env() -> Self {
        Self::from_lookup(|name| std::env::var(name).ok())
    }

    pub fn from_lookup(get: impl Fn(&str) -> Option<String>) -> Self {
        let count = |name: &str, default: usize| {
            let value = get(name).and_then(|v| v.trim().parse().ok());
            value.filter(|v| *v > 0).unwrap_or(default)
        };
        let cores = std::thread::available_parallelism().map_or(1, usize::from);
        let workers = count("OMR_WORKERS", cores);
        Self {
            cors_origins: origins(&get("OMR_CORS_ORIGINS").unwrap_or_default()),
            allowed_dir: get("OMR_ALLOWED_DIR")
                .map(|dir| dir.trim().to_owned())
                .filter(|dir| !dir.is_empty())
                .map(PathBuf::from),
            max_images: count("OMR_MAX_IMAGES", 100),
            max_image_pixels: count("OMR_MAX_IMAGE_PIXELS", 50_000_000),
            max_template_fields: count("OMR_MAX_TEMPLATE_FIELDS", 2000),
            max_body_bytes: count("OMR_MAX_BODY_MB", 50) << 20,
            review_threshold: get("OMR_REVIEW_THRESHOLD")
                .and_then(|v| v.trim().parse().ok())
                .filter(|v| (0.0..=1.0).contains(v))
                .unwrap_or(omr_engine::LOW_CONFIDENCE as f64),
            workers,
            max_requests: count("OMR_MAX_REQUESTS", 64),
            timeout: Duration::from_secs(count("OMR_TIMEOUT_SECONDS", 300) as u64),
        }
    }
}

fn origins(list: &str) -> Vec<String> {
    list.split(',')
        .map(|entry| entry.trim().trim_end_matches('/'))
        .filter(|entry| !entry.is_empty())
        .filter_map(|entry| {
            let origin = canonical_ipv6(entry).unwrap_or_else(|| entry.to_ascii_lowercase());
            let pattern = |c| matches!(c, '*' | '?' | '(' | '^' | '$' | '\\');
            if entry != "*" && origin.contains(pattern) {
                tracing::warn!(
                    "ignoring OMR_CORS_ORIGINS entry {entry:?}: only a lone '*' is a wildcard"
                );
                return None;
            }
            Some(origin)
        })
        .collect()
}

/// `http://[0:0:0:0:0:0:0:1]:80` the way browsers write it, `http://[::1]:80`
fn canonical_ipv6(origin: &str) -> Option<String> {
    let (scheme, rest) = origin.split_once("://[")?;
    let (host, port) = rest.split_once(']')?;
    let host: Ipv6Addr = host.parse().ok()?;
    Some(format!("{}://[{host}]{port}", scheme.to_ascii_lowercase()))
}
