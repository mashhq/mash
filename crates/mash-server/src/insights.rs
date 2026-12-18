//! Authenticated, bounded native Insights requests.
//! Authentication and shared admission precede every buffered request.
use super::{ApiError, App, Identity};
use axum::{
    extract::{Extension, Request, State},
    http::{HeaderMap, StatusCode, header::CONTENT_TYPE},
    response::{IntoResponse, Response},
};
use mash_model::AppError;
use mash_protocol::insights::forget::Forgot;
use mash_protocol::shared::client::analytics::RUNTIME_TIMEOUT_HEADER;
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
mod interpret;
mod reflection;
mod reports;
mod source;
mod writing;
pub(super) use writing::run as report_writing;

pub(super) use interpret::handle as interpret;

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

/// Canonical history has committed before saved results are cleaned.
pub(super) async fn forget_reflections(app: &App, group: &str, forgot: Forgot<'_>) {
    if let Some(root) = &app.insights_reports {
        reflection::forget::run(root, group, app.insights_capacity.clone(), forgot).await;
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
    };
    Ok(([(CONTENT_TYPE, "application/json")], answer).into_response())
}

#[cfg(test)]
mod tests;
