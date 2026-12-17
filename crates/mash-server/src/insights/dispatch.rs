//! Decoding and chart CPU work retain admission even if their waiter leaves.
use super::chart;
use crate::ApiError;
use axum::body::Bytes;
use mash_model::AppError;
use serde::{Deserialize, Serialize};
use std::time::Duration;
use tokio::sync::OwnedSemaphorePermit;

pub(super) enum Answer {
    Complete(Vec<u8>),
    Forward(Bytes),
}

#[derive(Deserialize)]
struct Operation<'a> {
    #[serde(borrow)]
    operation: std::borrow::Cow<'a, str>,
}

#[derive(Serialize)]
struct Failure<'a> {
    ok: bool,
    error: Detail<'a>,
}

#[derive(Serialize)]
struct Detail<'a> {
    code: Code,
    message: &'a str,
}

#[derive(Clone, Copy, Serialize)]
#[serde(rename_all = "snake_case")]
pub(super) enum Code {
    InvalidRequest,
    InvalidChart,
    InputTooLarge,
    ResultTooLarge,
    Deadline,
    WorkerFailed,
}

pub(super) fn failure(code: Code, message: &str) -> Vec<u8> {
    // Both strings are bounded constants or validator messages.
    serde_json::to_vec(&Failure { ok: false, error: Detail { code, message } })
        .unwrap_or_else(|_| br#"{"ok":false,"error":{"code":"worker_failed","message":"Unable to encode analytical error."}}"#.to_vec())
}

pub(super) fn invalid_request() -> Vec<u8> {
    failure(
        Code::InvalidRequest,
        "Request does not match the analytical protocol.",
    )
}

fn decode(body: Bytes) -> Answer {
    let chart = match serde_json::from_slice::<Operation<'_>>(&body) {
        Ok(operation) => operation.operation == "chart",
        Err(_) => return Answer::Complete(invalid_request()),
    };
    if chart {
        Answer::Complete(chart::execute(&body))
    } else {
        Answer::Forward(body)
    }
}

pub(super) async fn process(
    body: Bytes,
    permit: OwnedSemaphorePermit,
    timeout_ms: u32,
) -> Result<(Answer, Option<OwnedSemaphorePermit>), ApiError> {
    work(permit, timeout_ms, move || decode(body)).await
}

async fn work(
    permit: OwnedSemaphorePermit,
    timeout_ms: u32,
    decode: impl FnOnce() -> Answer + Send + 'static,
) -> Result<(Answer, Option<OwnedSemaphorePermit>), ApiError> {
    // spawn_blocking is not cancelled by dropping its JoinHandle. Moving the
    // permit inside prevents cancelled/timed-out requests admitting more work.
    let work = tokio::task::spawn_blocking(move || (decode(), permit));
    match tokio::time::timeout(Duration::from_millis(u64::from(timeout_ms)), work).await {
        Ok(result) => result
            .map(|(answer, permit)| (answer, Some(permit)))
            .map_err(|_| AppError::internal("Insights chart worker failed").into()),
        // The real permit still belongs to the detached worker.
        Err(_) => Ok((
            Answer::Complete(failure(
                Code::Deadline,
                "Analysis exceeded its execution deadline.",
            )),
            None,
        )),
    }
}

#[cfg(test)]
mod tests;
