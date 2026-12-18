//! Chart checks in Rust and bounded forwarding to the private numerical worker.
//! Authentication and shared admission precede every buffered request.
use super::{ApiError, App, Identity};
use axum::{
    extract::{Extension, Request, State},
    http::{HeaderMap, StatusCode, header::CONTENT_TYPE},
    response::{IntoResponse, Response},
};
use mash_model::AppError;
use mash_protocol::insights::forget::Forgot;
use mash_protocol::shared::client::analytics::{RUNTIME_RESPONSE_BYTES, RUNTIME_TIMEOUT_HEADER};
use std::time::Duration;

mod analysis;
mod analysis_input;
mod budget;
mod chart;
mod chart_metadata;
mod chart_rows;
mod chart_wire;
mod dates;
mod dispatch;
#[cfg(test)]
mod http_tests;
mod reflection;
mod reports;
mod source;

/// A concrete per-instance test boundary before canonical final reads.
#[cfg(test)]
#[derive(Default)]
pub(super) struct PreparePause {
    pub(crate) arrived: tokio::sync::Notify,
    pub(crate) resume: tokio::sync::Notify,
}

/// The largest request a runtime accepts, as for a local runtime's input.
const REQUEST_BYTES: usize = 257 * 1024 * 1024;
/// The longest a request may ask the runtime to work.
const MAX_TIMEOUT_MS: u32 = 150_000;
const DEFAULT_TIMEOUT_MS: u32 = 30_000;
/// Requests held in the server's memory at once on their way to the runtime.
const CONCURRENT: usize = 2;

pub(super) fn capacity() -> std::sync::Arc<tokio::sync::Semaphore> {
    std::sync::Arc::new(tokio::sync::Semaphore::new(CONCURRENT))
}

/// The worker's address and the bounded way to it.
pub(super) struct Runtime {
    url: String,
    /// What a worker any local program can reach asks of every request.
    token: Option<String>,
    client: reqwest::Client,
}

impl Runtime {
    pub(super) fn new(url: String, token: Option<String>) -> Result<Self, AppError> {
        let client = reqwest::Client::builder()
            .redirect(reqwest::redirect::Policy::none())
            .connect_timeout(Duration::from_secs(5))
            .build()
            .map_err(|_| AppError::internal("could not configure the Insights client"))?;
        Ok(Self { url, token, client })
    }

    /// Sends one encoded request for `group` and returns the encoded answer.
    async fn forward(
        &self,
        group: &str,
        timeout_ms: u32,
        body: axum::body::Bytes,
    ) -> Result<Vec<u8>, ApiError> {
        let mut request = self.client.post(format!("{}/run", self.url));
        if let Some(token) = &self.token {
            request = request.bearer_auth(token);
        }
        let mut response = request
            .header(CONTENT_TYPE, "application/json")
            .header(RUNTIME_TIMEOUT_HEADER, timeout_ms)
            // A group's saved reports are kept under a name that is no path.
            .header(
                "x-mash-reports",
                blake3::hash(group.as_bytes()).to_hex().as_str(),
            )
            .timeout(Duration::from_millis(u64::from(timeout_ms)) + Duration::from_secs(45))
            .body(body)
            .send()
            .await
            .map_err(|_| unavailable())?;
        if response.status() != StatusCode::OK {
            return Err(AppError::shared("the Mash Insights runtime refused the request").into());
        }
        let mut bytes = Vec::new();
        while let Some(chunk) = response
            .chunk()
            .await
            .map_err(|_| AppError::shared("the Mash Insights runtime's answer was interrupted"))?
        {
            if chunk.len() > RUNTIME_RESPONSE_BYTES.saturating_sub(bytes.len()) {
                return Err(AppError::shared(
                    "the Mash Insights runtime's answer exceeds its byte limit",
                )
                .into());
            }
            bytes.extend_from_slice(&chunk);
        }
        Ok(bytes)
    }
}

impl Runtime {
    /// After a forget commits: remove the group's reflection copies that may
    /// hold the chat, within a short bound, and say how many went. A copy
    /// left behind, by a runtime that is busy, absent or older, is still
    /// deleted when its period is next read, so a failure is only logged.
    ///
    /// A forgotten memory record is treated the same way: the copies are the
    /// months written with it, and every kept copy of a month's facts.
    pub(super) async fn forget_reflections(&self, group: &str, forgot: Forgot<'_>) -> Option<u64> {
        use mash_protocol::insights::forget;
        let body = forget::encoded(forgot).ok()?;
        let answer = tokio::time::timeout(
            Duration::from_millis(u64::from(forget::TIMEOUT_MS)),
            self.forward(group, forget::TIMEOUT_MS, body.into()),
        )
        .await;
        let failure = match answer {
            Err(_) => "the runtime did not answer in time".to_owned(),
            Ok(Err(ApiError(_, error))) => error.error.message,
            Ok(Ok(bytes)) => match forget::removed(&bytes) {
                Ok(removed) => return Some(removed),
                Err(error) => error.error.message,
            },
        };
        tracing::warn!(error = %failure, "Insights kept its reflection copies after a forget");
        None
    }
}

/// A server with no runtime, or one that does not answer, says so with a
/// status its clients tell apart from a refused request.
fn unavailable() -> ApiError {
    ApiError(
        StatusCode::SERVICE_UNAVAILABLE,
        AppError::configuration(
            "This Mash server has no Mash Insights runtime running. `mash insights install` on the computer that runs its service turns one on",
        ),
    )
}

fn timeout(headers: &HeaderMap) -> Result<u32, ApiError> {
    let Some(value) = headers.get(RUNTIME_TIMEOUT_HEADER) else {
        return Ok(DEFAULT_TIMEOUT_MS);
    };
    value
        .to_str()
        .ok()
        .and_then(|text| text.parse::<u32>().ok())
        .filter(|timeout| (1..=MAX_TIMEOUT_MS).contains(timeout))
        .ok_or_else(|| {
            ApiError(
                StatusCode::BAD_REQUEST,
                AppError::usage("invalid Mash Insights deadline"),
            )
        })
}

/// Canonical history has committed before either private writer cleans its copies.
pub(super) async fn forget_reflections(app: &App, group: &str, forgot: Forgot<'_>) {
    if let Some(root) = &app.insights_reports {
        reflection::forget::run(root, group, app.insights_capacity.clone(), forgot).await;
    }
    if let Some(runtime) = &app.insights {
        runtime.forget_reflections(group, forgot).await;
    }
}

#[expect(
    clippy::too_many_lines,
    reason = "native operations share the authenticated request's one admission and deadline"
)]
pub(super) async fn run(
    State(app): State<App>,
    Extension(identity): Extension<Identity>,
    client: Option<Extension<crate::window::Client>>,
    asking: crate::usage::Asking,
    request: Request,
) -> Result<Response, ApiError> {
    let timeout_ms = timeout(request.headers())?;
    // Capacity precedes buffering, so waiting requests hold no memory here.
    let permit = app
        .insights_capacity
        .clone()
        .acquire_owned()
        .await
        .map_err(|_| AppError::internal("Insights capacity unavailable"))?;
    let body = tokio::time::timeout(
        Duration::from_mins(2),
        axum::body::to_bytes(request.into_body(), REQUEST_BYTES),
    )
    .await
    .map_err(|_| AppError::usage("Mash Insights request timed out"))?
    .map_err(|_| {
        AppError::usage("Mash Insights request exceeds its body limit or could not be read")
    })?;
    let cancelled = analysis::Cancellation(std::sync::Arc::new(
        std::sync::atomic::AtomicBool::new(false),
    ));
    let deadline = std::time::Instant::now() + Duration::from_millis(u64::from(timeout_ms));
    let (answer, permit) =
        dispatch::process(body, permit, timeout_ms, deadline, cancelled.0.clone()).await?;
    let answer = match answer {
        dispatch::Answer::Complete(answer) => answer,
        dispatch::Answer::Prepare(input) => {
            let permit = permit
                .ok_or_else(|| AppError::internal("Insights admission was released before work"))?;
            analysis::run(
                &app,
                &identity,
                client.as_deref(),
                asking,
                *input,
                permit,
                deadline,
                cancelled.0.clone(),
            )
            .await?
        }
        dispatch::Answer::Reflection(input) => {
            let permit = permit
                .ok_or_else(|| AppError::internal("Insights admission was released before work"))?;
            reflection::Request {
                app: &app,
                identity: &identity,
                client: client.as_deref(),
                asking,
                reports: app
                    .insights_reports
                    .as_deref()
                    .map(std::path::PathBuf::as_path),
                deadline,
                cancelled: cancelled.0.clone(),
            }
            .run(*input, permit)
            .await?
        }
        dispatch::Answer::Forget(input) => {
            let permit = permit
                .ok_or_else(|| AppError::internal("Insights admission was released before work"))?;
            reflection::forget_request::run(
                *input,
                app.insights_reports
                    .as_deref()
                    .map(std::path::PathBuf::as_path),
                &identity.group_id,
                permit,
                deadline,
                cancelled.0.clone(),
            )
            .await?
        }
        dispatch::Answer::Document(input) => {
            let permit = permit
                .ok_or_else(|| AppError::internal("Insights admission was released before work"))?;
            reflection::documents::Request {
                app: &app,
                identity: &identity,
                client: client.as_deref(),
                asking,
                reports: app
                    .insights_reports
                    .as_deref()
                    .map(std::path::PathBuf::as_path),
                deadline,
                cancelled: cancelled.0.clone(),
            }
            .run(*input, permit)
            .await?
        }
        dispatch::Answer::Reports(input) => {
            let permit = permit
                .ok_or_else(|| AppError::internal("Insights admission was released before work"))?;
            reports::runtime::Context {
                app: &app,
                identity: &identity,
                client: client.as_deref(),
                asking,
                reports: app
                    .insights_reports
                    .as_deref()
                    .map(std::path::PathBuf::as_path),
                deadline,
                cancelled: cancelled.0.clone(),
            }
            .run(input, permit)
            .await?
        }
        dispatch::Answer::Forward(body) => {
            app.insights
                .as_ref()
                .ok_or_else(unavailable)?
                .forward(&identity.group_id, timeout_ms, body)
                .await?
        }
    };
    Ok(([(CONTENT_TYPE, "application/json")], answer).into_response())
}

#[cfg(test)]
mod tests;
