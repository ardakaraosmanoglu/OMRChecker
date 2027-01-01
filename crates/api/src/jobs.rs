//! Reads sheets on their own threads, a limited number at a time.

use std::path::PathBuf;
use std::sync::Arc;

use axum::body::Bytes;
use futures_util::{StreamExt, TryStreamExt, stream};
use omr_engine::imaging::{DecodeError, Gray, PdfPages};
use omr_engine::{Engine, Photo, Template};
use serde_json::Value;
use tokio::sync::Semaphore;

use crate::error::ApiError;
use crate::results::{self, Design, Extras, Failure};
use crate::upload::decode_error;

/// Long side of a rendered PDF page: an A4 sheet at 200 dpi
pub const PDF_LONG_SIDE: usize = 2339;

pub enum Source {
    Upload(Bytes),
    Page(Arc<PdfPages>, usize),
    /// Read when its turn comes; what is wrong with it only fails this one result
    File(PathBuf),
}

pub struct Item {
    pub name: String,
    pub source: Source,
}

pub struct Task {
    /// Sheets the photos may show
    pub designs: Arc<Vec<Design>>,
    pub marker: Option<Gray>,
    pub extras: Extras,
    pub max_pixels: usize,
    pub threshold: f64,
}

/// Runs `work` on a thread that may block, once one of the `workers` is free. The slot stays
/// taken until the work is done, even when nobody waits for it any more.
pub async fn run<T: Send + 'static>(
    workers: &Arc<Semaphore>,
    work: impl FnOnce() -> T + Send + 'static,
) -> Option<T> {
    let permit = workers.clone().acquire_owned().await.ok()?;
    let handle = tokio::task::spawn_blocking(move || {
        let _permit = permit;
        work()
    });
    // a panic is reported by the hook; here it is only a missing result
    handle.await.ok()
}

/// Results in the order of the items. No more than `at_once` items of one request are in the
/// queue, so a large request does not keep a small one waiting until it is done.
pub async fn read_all(
    workers: &Arc<Semaphore>,
    at_once: usize,
    items: Vec<Item>,
    task: Arc<Task>,
) -> Result<Vec<Value>, ApiError> {
    stream::iter(items)
        .map(|item| {
            let task = task.clone();
            async move {
                let name = item.name.clone();
                let threshold = task.threshold;
                run(workers, move || read_one(item, &task))
                    .await
                    .unwrap_or_else(|| Ok(results::failed(&name, Failure::Internal, threshold)))
            }
        })
        .buffered(at_once)
        .try_collect()
        .await
}

fn read_one(item: Item, task: &Task) -> Result<Value, ApiError> {
    let from_file = matches!(item.source, Source::File(_));
    let photo = match item.source {
        Source::Upload(data) => Photo::decode(&data, task.max_pixels),
        Source::Page(pages, k) => pages.render(k).map(Photo::from_gray),
        Source::File(path) => std::fs::read(path)
            .map_err(|_| DecodeError::Corrupt)
            .and_then(|data| Photo::decode(&data, task.max_pixels)),
    };
    let failed = |failure| results::failed(&item.name, failure, task.threshold);
    let photo = match photo {
        Ok(photo) => photo,
        Err(_) if from_file => return Ok(failed(Failure::Undecodable)),
        Err(error) => return Err(decode_error(error, "image")),
    };
    let templates: Vec<&Template> = task.designs.iter().map(|d| &d.template).collect();
    Ok(
        match Engine::default().read_any(&photo, &templates, task.marker.as_ref()) {
            Ok((k, sheet)) => results::read(
                &item.name,
                (&photo, &sheet),
                &task.designs[k],
                task.extras,
                task.threshold,
            ),
            Err(_) => failed(Failure::SheetNotFound),
        },
    )
}
