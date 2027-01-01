//! The HTTP service around [`omr_engine`]. See `docs/API.md` and `/api/openapi.json`.

#![forbid(unsafe_code)]

mod config;
mod directory;
mod error;
mod jobs;
mod python;
mod results;
mod schema;
mod upload;

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use axum::Router;
use axum::body::{Body, Bytes};
use axum::extract::{DefaultBodyLimit, FromRequest, Multipart, RawQuery, Request, State};
use axum::http::{HeaderMap, HeaderValue, StatusCode, header};
use axum::middleware::{self, Next};
use axum::response::{Html, IntoResponse, Json, Response};
use axum::routing::{get, post};
use futures_util::StreamExt;
use omr_engine::Template;
use omr_engine::imaging::{Format, Gray, Limits, PdfPages, decode};
use serde_json::{Map, Value, json};
use tokio::sync::Semaphore;
use tower_http::cors::{AllowHeaders, AllowMethods, AllowOrigin, CorsLayer};

pub use config::Config;
use error::ApiError;
use jobs::{Item, Source, Task};
use results::{CUSTOM, Design, Extras};
use upload::Form;

/// The sheets read when a request brings no template of its own
const DEFAULT_TEMPLATES: [(&str, &str); 2] = [
    ("tyt_v1", include_str!("../../../templates/tyt_v1.json")),
    ("tyt_v2", include_str!("../../../templates/tyt_v2.json")),
];
const DEFAULT_MARKER: &[u8] = include_bytes!("../../../templates/omr_marker.jpg");
const OPENAPI: &str = include_str!("openapi.json");
/// Takes a photo with a phone and shows what was read
const SCAN_PAGE: &str = include_str!("scan.html");

#[derive(Clone)]
pub struct App(Arc<Inner>);

struct Inner {
    config: Config,
    workers: Arc<Semaphore>,
    requests: Semaphore,
    stopping: AtomicBool,
    default_designs: Arc<Vec<Design>>,
    default_marker: Gray,
}

impl App {
    pub fn new(config: Config) -> Self {
        let parse = |(name, text): (&'static str, &str)| {
            let source: Map<String, Value> = serde_json::from_str(text).expect("built in");
            let json = Value::Object(source.clone());
            Design {
                name,
                template: Template::from_json(&json).expect("built in"),
                source,
            }
        };
        let marker = decode(DEFAULT_MARKER, &Limits::default());
        Self(Arc::new(Inner {
            workers: Arc::new(Semaphore::new(config.workers)),
            requests: Semaphore::new(config.max_requests),
            stopping: AtomicBool::new(false),
            default_designs: Arc::new(DEFAULT_TEMPLATES.map(parse).into()),
            default_marker: marker.expect("built in").0,
            config,
        }))
    }

    /// From now on `/api/ready` says no; requests that are here are still answered
    pub fn stop(&self) {
        self.0.stopping.store(true, Ordering::Relaxed);
    }

    pub fn router(&self) -> Router {
        let config = &self.0.config;
        let mut router = Router::new()
            .route("/", get(index))
            .route("/tara", get(|| async { Html(SCAN_PAGE) }))
            .route("/api/health", get(health))
            .route("/api/ready", get(ready))
            .route("/api/openapi.json", get(openapi))
            .route("/api/omr/process", post(process))
            .route("/api/omr/batch", post(process))
            .route("/api/omr/validate-template", post(validate_template))
            .fallback(|| async { ApiError::new(StatusCode::NOT_FOUND, "not_found", "Not Found") })
            .method_not_allowed_fallback(|| async {
                let status = StatusCode::METHOD_NOT_ALLOWED;
                ApiError::new(status, "method_not_allowed", "Method Not Allowed")
            })
            .layer(DefaultBodyLimit::max(config.max_body_bytes));
        if !config.cors_origins.is_empty() {
            let allowed = config.cors_origins.clone();
            let any = allowed.iter().any(|o| o == "*");
            let origin = AllowOrigin::predicate(move |origin: &HeaderValue, _| {
                any || allowed.iter().any(|o| o.as_bytes() == origin.as_bytes())
            });
            router = router.layer(
                CorsLayer::new()
                    .allow_origin(origin)
                    .allow_methods(AllowMethods::mirror_request())
                    .allow_headers(AllowHeaders::mirror_request()),
            );
        }
        router
            .layer(middleware::from_fn(log))
            .with_state(self.clone())
    }
}

/// One line per request. File names, answers and addresses are personal data and stay out.
async fn log(request: Request, next: Next) -> Response {
    let start = Instant::now();
    let method = request.method().clone();
    let path = request.uri().path().to_owned();
    let response = next.run(request).await;
    let (status, ms) = (response.status().as_u16(), start.elapsed().as_millis());
    // an unknown path can hold anything
    let path = if status == 404 { "(unknown)" } else { &path };
    tracing::info!(%method, path, status, ms, "request");
    response
}

async fn index() -> Json<Value> {
    Json(json!({
        "name": "OMR Checker API",
        "version": env!("CARGO_PKG_VERSION"),
        "endpoints": {
            "POST /api/omr/process": "Process single or multiple OMR images",
            "POST /api/omr/batch": "Batch process multiple images",
            "POST /api/omr/validate-template": "Validate template.json structure",
            "GET /api/health": "Health check endpoint",
            "GET /api/ready": "Whether new work is accepted right now",
            "GET /api/openapi.json": "Description of this API",
        },
    }))
}

async fn health() -> Json<Value> {
    Json(json!({"status": "healthy", "service": "OMR Checker API"}))
}

async fn ready(State(app): State<App>) -> Response {
    let ready = !app.0.stopping.load(Ordering::Relaxed) && app.0.requests.available_permits() > 0;
    let (status, text) = match ready {
        true => (StatusCode::OK, "ready"),
        false => (StatusCode::SERVICE_UNAVAILABLE, "not_ready"),
    };
    (status, Json(json!({"status": text}))).into_response()
}

async fn openapi() -> impl IntoResponse {
    ([(header::CONTENT_TYPE, "application/json")], OPENAPI)
}

fn content_type(headers: &HeaderMap) -> String {
    let value = headers.get(header::CONTENT_TYPE);
    let value = value.and_then(|v| v.to_str().ok()).unwrap_or_default();
    value.to_ascii_lowercase()
}

fn is_json(content_type: &str) -> bool {
    let kind = content_type.split(';').next().unwrap_or_default().trim();
    kind == "application/json" || (kind.starts_with("application/") && kind.ends_with("+json"))
}

/// Receives a body without keeping it. Many clients send all of it before they look at the
/// answer, and see only a broken connection when nobody listens.
async fn discard(request: Request, limit: usize) {
    let mut left = limit;
    let mut body = request.into_body().into_data_stream();
    let receive = async {
        while let Some(Ok(part)) = body.next().await {
            left = left.saturating_sub(part.len());
            if left == 0 {
                break;
            }
        }
    };
    let _ = tokio::time::timeout(Duration::from_secs(10), receive).await;
}

impl App {
    /// Takes one of the places for requests, before their body fills any memory
    async fn admitted<T, F: Future<Output = Result<T, ApiError>>>(
        &self,
        request: Request,
        work: impl FnOnce(Request) -> F,
    ) -> Result<T, ApiError> {
        let config = &self.0.config;
        let length = request.headers().get(header::CONTENT_LENGTH);
        let length = length.and_then(|v| v.to_str().ok()?.parse::<usize>().ok());
        if length.is_some_and(|n| n > config.max_body_bytes) {
            discard(request, 4 * config.max_body_bytes).await;
            return Err(upload::too_large(config.max_body_bytes >> 20));
        }
        let Ok(_place) = self.0.requests.try_acquire() else {
            discard(request, 4 * config.max_body_bytes).await;
            return Err(ApiError::new(
                StatusCode::SERVICE_UNAVAILABLE,
                "overloaded",
                "Too many requests are being processed. Try again shortly.",
            ));
        };
        let late = |_| {
            let message = "The request took too long and was given up";
            ApiError::new(StatusCode::GATEWAY_TIMEOUT, "timeout", message)
        };
        tokio::time::timeout(config.timeout, work(request))
            .await
            .map_err(late)?
    }

    async fn form(&self, request: Request) -> Result<Form, ApiError> {
        match Multipart::from_request(request, &()).await {
            Ok(parts) => Form::read(parts, self.0.config.max_body_bytes >> 20).await,
            // no boundary: nothing can be found in the body
            Err(_) => Ok(Form::default()),
        }
    }

    async fn json_object(&self, request: Request) -> Result<Map<String, Value>, ApiError> {
        let body = Bytes::from_request(request, &())
            .await
            .map_err(|rejection| match rejection.status() {
                StatusCode::PAYLOAD_TOO_LARGE => {
                    upload::too_large(self.0.config.max_body_bytes >> 20)
                }
                _ => ApiError::bad("bad_request", "The body could not be read"),
            })?;
        serde_json::from_slice(&body)
            .map_err(|_| ApiError::bad("invalid_json", "Request body must be a JSON object"))
    }

    /// Runs `work` that must not block other requests, in a slot for sheets
    async fn blocking<T: Send + 'static>(
        &self,
        work: impl FnOnce() -> Result<T, ApiError> + Send + 'static,
    ) -> Result<T, ApiError> {
        jobs::run(&self.0.workers, work).await.unwrap_or_else(|| {
            Err(ApiError::new(
                StatusCode::INTERNAL_SERVER_ERROR,
                "internal_error",
                "Internal server error",
            ))
        })
    }

    fn checked_template(&self, source: Map<String, Value>) -> Result<Value, ApiError> {
        let report = schema::check_template(&source, &self.0.config);
        if report.errors.is_empty() {
            return Ok(Value::Object(source));
        }
        Err(ApiError {
            details: report.errors,
            ..ApiError::bad("invalid_template", "Template is invalid")
        })
    }

    async fn read_upload(&self, form: Form) -> Result<Value, ApiError> {
        let config = &self.0.config;
        let count = form.files("image").count();
        if count == 0 {
            return Err(ApiError::bad("missing_image", "No image file provided"));
        }
        if count > config.max_images {
            return Err(upload::too_many_images(config.max_images));
        }
        let extras = Extras {
            image: form.flag("include_image")?,
            aligned: form.flag("include_aligned")?,
        };
        form.flag("auto_align")?;

        let (mut names, mut sources) = (Vec::new(), Vec::new());
        for (file_name, content) in form.files("image") {
            let (format, name) =
                upload::check_image(file_name, content, "image", config.max_image_pixels)?;
            let content = content.clone();
            if format != Format::Pdf {
                names.push(name);
                sources.push(Source::Upload(content));
                continue;
            }
            let left = config.max_images.saturating_sub(sources.len());
            let pages = self
                .blocking(move || {
                    PdfPages::open(&content, left, jobs::PDF_LONG_SIDE)
                        .map_err(|error| upload::decode_error(error, "image"))
                })
                .await?;
            let pages = Arc::new(pages);
            let stem = name
                .rsplit_once('.')
                .map_or(name.as_str(), |(stem, _)| stem);
            for k in 0..pages.count() {
                names.push(match pages.count() {
                    1 => name.clone(),
                    _ => format!("{stem}_page{}.pdf", k + 1),
                });
                sources.push(Source::Page(pages.clone(), k));
            }
        }
        if sources.len() > config.max_images {
            return Err(upload::too_many_images(config.max_images));
        }

        let template = form.json("template")?;
        let template = template.map(|t| self.checked_template(t)).transpose()?;
        // read only to refuse what was always refused: no setting changes a reading any more
        form.json("config")?;
        let marker = match form.file("marker") {
            Some((name, content)) => {
                let limit = config.max_image_pixels;
                upload::check_image(name, content, "marker", limit)?;
                let content = content.clone();
                let decoded = self.blocking(move || {
                    let limits = Limits {
                        max_pixels: limit,
                        ..Limits::default()
                    };
                    decode(&content, &limits).map_err(|e| upload::decode_error(e, "marker"))
                });
                decoded.await?.0
            }
            None => self.0.default_marker.clone(),
        };
        let names = upload::unique_names(names);
        let items: Vec<Item> = names
            .into_iter()
            .zip(sources)
            .map(|(name, source)| Item { name, source })
            .collect();
        let designs = match template {
            None => self.0.default_designs.clone(),
            Some(json) => match Template::from_json(&json) {
                Ok(template) => Arc::new(vec![Design {
                    name: CUSTOM,
                    template,
                    source: json.as_object().cloned().unwrap_or_default(),
                }]),
                Err(error) => return Ok(self.unusable(&items, &error.to_string())),
            },
        };
        let single = items.len() == 1;
        let extras = Extras {
            aligned: extras.aligned && single,
            ..extras
        };
        let mut results = self
            .read_items(items, designs, Some(marker), extras)
            .await?;
        Ok(match results.pop() {
            Some(result) if single => result,
            last => results::batch(results.into_iter().chain(last).collect()),
        })
    }

    /// The template follows the schema but describes no possible sheet, for example with
    /// bubbles outside the page. That was never a request error, only a failed result.
    fn unusable(&self, items: &[Item], reason: &str) -> Value {
        let results = items.iter().map(|item| {
            let threshold = self.0.config.review_threshold;
            let mut result = results::failed(&item.name, results::Failure::Internal, threshold);
            result["details"] = json!([format!("template: {reason}")]);
            result
        });
        let mut results: Vec<Value> = results.collect();
        match results.len() {
            1 => results.remove(0),
            _ => results::batch(results),
        }
    }

    async fn read_items(
        &self,
        items: Vec<Item>,
        designs: Arc<Vec<Design>>,
        marker: Option<Gray>,
        extras: Extras,
    ) -> Result<Vec<Value>, ApiError> {
        let config = &self.0.config;
        let task = Task {
            designs,
            marker,
            extras,
            max_pixels: config.max_image_pixels,
            threshold: config.review_threshold,
        };
        jobs::read_all(&self.0.workers, config.workers, items, Arc::new(task)).await
    }
}

async fn process(
    State(app): State<App>,
    RawQuery(query): RawQuery,
    headers: HeaderMap,
    request: Request<Body>,
) -> Result<Response, ApiError> {
    let start = Instant::now();
    let kind = content_type(&headers);
    let mut as_csv = query.is_some_and(|q| q.split('&').any(|pair| pair == "format=csv"));
    let mut result = app
        .admitted(request, async |request| {
            if kind.contains("multipart/form-data") {
                let form = app.form(request).await?;
                as_csv |= form.field("format") == Some(b"csv");
                app.read_upload(form).await
            } else if is_json(&kind) {
                let options = app.json_object(request).await?;
                app.read_directory(options).await
            } else {
                Err(ApiError::bad(
                    "invalid_request_format",
                    "Invalid request format. Use multipart/form-data for file uploads or JSON \
                     for directory path.",
                ))
            }
        })
        .await?;
    if as_csv {
        let headers = [
            (header::CONTENT_TYPE, "text/csv; charset=utf-8"),
            (
                header::CONTENT_DISPOSITION,
                "attachment; filename=omr_results.csv",
            ),
        ];
        return Ok((headers, results::csv(&result)).into_response());
    }
    let seconds = start.elapsed().as_secs_f64();
    result["processing_time"] = json!((seconds * 100.0).round() / 100.0);
    Ok(Json(result).into_response())
}

async fn validate_template(
    State(app): State<App>,
    headers: HeaderMap,
    request: Request<Body>,
) -> Result<Json<Value>, ApiError> {
    let kind = content_type(&headers);
    app.admitted(request, async |request| {
        let template = if is_json(&kind) {
            app.json_object(request).await?
        } else {
            let form = app.form(request).await?;
            let sent = form.files("template").next();
            let (_, content) =
                sent.ok_or_else(|| ApiError::bad("missing_template", "No template provided"))?;
            upload::parse_object(content, "template")?
        };
        let mut report = schema::check_template(&template, &app.0.config);
        // the schema does not notice a sheet that cannot exist, such as bubbles beside the page
        if report.errors.is_empty()
            && let Err(error) = Template::from_json(&Value::Object(template))
        {
            report.errors.push(format!("template: {error}"));
        }
        Ok(Json(json!({
            "status": "success",
            "valid": report.errors.is_empty(),
            "errors": report.errors,
            "warnings": report.warnings,
        })))
    })
    .await
}
