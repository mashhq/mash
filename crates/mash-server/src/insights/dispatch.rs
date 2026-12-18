//! Decoding and chart CPU work retain admission even if their waiter leaves.
use super::{analysis_input, chart};
use crate::ApiError;
use axum::body::Bytes;
use mash_model::AppError;
use serde::{Deserialize, Serialize};
use std::time::Duration;
use tokio::sync::OwnedSemaphorePermit;

pub(super) enum Answer {
    Complete(Vec<u8>),
    Prepare(Box<analysis_input::Input>),
    Reflection(Box<super::reflection::input::Input>),
    Forget(Box<super::reflection::forget_request::Input>),
    Reports(super::reports::runtime::Request),
    Document(Box<super::reflection::documents::input::Input>),
}

#[derive(Deserialize)]
struct Operation<'a> {
    #[serde(borrow)]
    operation: &'a serde_json::value::RawValue,
}

/// Bound the spelling before unescaping: every accepted ASCII character can
/// occupy at most six JSON bytes. Borrowed `RawValue` skips escaped strings
/// without filling `serde_json`'s string scratch (locked 1.0.157 `SliceRead`).
pub(super) fn tag(
    raw: &serde_json::value::RawValue,
    characters: usize,
) -> Result<std::borrow::Cow<'_, str>, ()> {
    #[derive(Deserialize)]
    struct Tag<'a>(#[serde(borrow)] std::borrow::Cow<'a, str>);
    if raw.get().len() > 6 * characters + 2 {
        return Err(());
    }
    serde_json::from_str::<Tag<'_>>(raw.get())
        .map(|tag| tag.0)
        .map_err(|_| ())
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
    InvalidOptions,
    InputTooLarge,
    ResultTooLarge,
    Deadline,
    WorkerFailed,
    UnknownSelection,
    InvalidDataset,
    SourceChanged,
    AnalysisBudget,
    Cancelled,
    AnalysisTimeout,
    SchemaIncompatible,
    InvalidWriteup,
    InvalidReflection,
    ReportsUnavailable,
    ReflectionLimit,
    ReportsBusy,
    EmptyAnalysis,
    TimelineTooLarge,
    EmbeddingsRequired,
    InvalidEmbeddings,
    InvalidCategory,
    InvalidReportId,
    InvalidReport,
    InvalidReportDefinition,
    ReportLimit,
    ReportConflict,
    ReportHistoryChanged,
    ReportEvidenceChanged,
    ReportNotFound,
    UpgradeRequired,
    QuestionConflict,
    QueryRequired,
    DatasetRequired,
    ResultMismatch,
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

fn decode(body: &[u8], work: &super::analysis::topics::Work<'_>) -> Answer {
    let operation = match serde_json::from_slice::<Operation<'_>>(body) {
        // reflection_prompts is the longest currently accepted runtime tag.
        Ok(operation) => match tag(operation.operation, "reflection_prompts".len()) {
            Ok(tag) => tag,
            Err(()) => return Answer::Complete(invalid_request()),
        },
        Err(_) => return Answer::Complete(invalid_request()),
    };
    if matches!(operation.as_ref(), "question_methods" | "question_patterns") {
        // The retired request intentionally ignores its old plan payload.
        // Neither the payload nor a Python process participates in the refusal.
        Answer::Complete(failure(
            Code::UpgradeRequired,
            "Question plans have been retired. Update Mash on this computer to use direct evidence tools and saved question wording. Your saved questions have not been changed.",
        ))
    } else if operation == "chart" {
        Answer::Complete(chart::execute(body))
    } else if operation == "analysis" {
        match analysis_input::decode(body, work) {
            Ok(Some(input)) => Answer::Prepare(Box::new(input)),
            Ok(None) => Answer::Complete(invalid_request()),
            Err(error) => Answer::Complete(error),
        }
    } else if operation == "report" || operation == "report_inspect" {
        match super::reports::service::decode(body, work) {
            Ok(input) => Answer::Reports(super::reports::runtime::Request::Report(Box::new(input))),
            Err(error) => Answer::Complete(super::reports::runtime::report_input_error(&error)),
        }
    } else if operation == "saved_questions" {
        match super::reports::runtime::decode_questions(body, work) {
            Ok(input) => Answer::Reports(super::reports::runtime::Request::Questions(input)),
            Err(error) => Answer::Complete(error),
        }
    } else if matches!(
        operation.as_ref(),
        "document_read" | "document_section" | "document_lookup"
    ) {
        match super::reflection::documents::input::decode(body, work) {
            Ok(input) => Answer::Document(Box::new(input)),
            Err(error) => Answer::Complete(error),
        }
    } else if operation == "document" {
        match super::reports::documents::service::decode(body, work) {
            Ok(input) => {
                Answer::Reports(super::reports::runtime::Request::Document(Box::new(input)))
            }
            Err(error) => Answer::Complete(super::reports::runtime::document_input_error(&error)),
        }
    } else if operation == "reflection_forget" {
        match super::reflection::forget_request::decode(body, work) {
            Ok(input) => Answer::Forget(Box::new(input)),
            Err(error) => Answer::Complete(error),
        }
    } else {
        match super::reflection::input::decode(body, work) {
            Ok(Some(input)) => Answer::Reflection(Box::new(input)),
            Ok(None) => Answer::Complete(invalid_request()),
            Err(error) => Answer::Complete(error),
        }
    }
}

pub(super) async fn process(
    body: Bytes,
    permit: OwnedSemaphorePermit,
    timeout_ms: u32,
    deadline: std::time::Instant,
    cancelled: std::sync::Arc<std::sync::atomic::AtomicBool>,
) -> Result<(Answer, Option<OwnedSemaphorePermit>), ApiError> {
    work(permit, timeout_ms, move || {
        decode(
            &body,
            &super::analysis::topics::Work {
                deadline,
                cancelled: &cancelled,
                max_bytes: super::budget::DECODED_BYTES,
            },
        )
    })
    .await
}

async fn work(
    permit: OwnedSemaphorePermit,
    timeout_ms: u32,
    decode: impl FnOnce() -> Answer + Send + 'static,
) -> Result<(Answer, Option<OwnedSemaphorePermit>), ApiError> {
    match task(permit, Duration::from_millis(u64::from(timeout_ms)), decode).await? {
        Some((answer, permit)) => Ok((answer, Some(permit))),
        None => Ok((Answer::Complete(deadline()), None)),
    }
}

pub(super) fn deadline() -> Vec<u8> {
    failure(Code::Deadline, "Analysis exceeded its execution deadline.")
}

pub(super) async fn task<T: Send + 'static>(
    permit: OwnedSemaphorePermit,
    limit: Duration,
    operation: impl FnOnce() -> T + Send + 'static,
) -> Result<Option<(T, OwnedSemaphorePermit)>, ApiError> {
    // spawn_blocking is not cancelled by dropping its JoinHandle. Moving the
    // permit inside prevents cancelled/timed-out requests admitting more work.
    let work = tokio::task::spawn_blocking(move || (operation(), permit));
    match tokio::time::timeout(limit, work).await {
        Ok(result) => result
            .map(Some)
            .map_err(|_| AppError::internal("Insights worker failed").into()),
        // The real permit still belongs to the detached worker.
        Err(_) => Ok(None),
    }
}

#[cfg(test)]
mod tests;
