//! What the Mash Insights runtime answers, and the request that removes what
//! was forgotten from it. After a chat or a memory record is forgotten, the
//! runtime that keeps a group's reflections deletes every copy that may hold
//! it: each writeup whose period held the chat or was written with the
//! record, and every kept copy of a period's facts. The server asks its own
//! runtime after the forget commits; a machine with a local runtime asks that
//! one too, because its copies are kept beside its configuration.
pub mod document_sections;
pub mod documents;
pub mod interpret;
mod query;
pub mod questions;
pub mod reflection;
pub mod report_writing;
pub mod reports;
pub use query::Query;

use crate::AppError;
use serde::Deserialize;
use serde::de::DeserializeOwned;
use std::time::Duration;

pub mod analysis;
pub mod analysis_result;
mod chart;
pub mod stored_topics;
pub use chart::{Chart, ChartKind, ChartLayout, ChartNormalization, ChartOrientation};
mod result;
pub use result::{Provenance, ResultSet};

#[derive(Deserialize)]
#[serde(untagged)]
enum ProcessResponse<T> {
    Success { ok: bool, result: T },
    Failure { ok: bool, error: ProcessError },
}

#[derive(Deserialize)]
struct ProcessError {
    code: String,
    message: String,
}

/// The result in one encoded answer, or the runtime's own error. The
/// runtime stops work at the deadline it was given, `limit`, and says so
/// with `deadline` or `analysis_timeout`: that is the request's own time limit.
pub fn answer<T: DeserializeOwned>(output: &[u8], limit: Option<Duration>) -> Result<T, AppError> {
    let response: ProcessResponse<T> = serde_json::from_slice(output)
        .map_err(|_| AppError::usage("Mash Insights returned an incompatible response"))?;
    match response {
        ProcessResponse::Success { ok: true, result } => Ok(result),
        ProcessResponse::Failure { ok: false, error } => match limit {
            _ if error.code == "source_changed" => Err(AppError::new(
                9,
                mash_model::ErrorKind::SourceChanged,
                error.message,
                false,
            )),
            Some(limit) if matches!(error.code.as_str(), "deadline" | "analysis_timeout") => {
                Err(AppError::query_timeout(limit))
            }
            _ => Err(AppError::usage(format!(
                "Mash Insights {}: {}",
                error.code, error.message
            ))),
        },
        _ => Err(AppError::usage(
            "Mash Insights returned an invalid success marker",
        )),
    }
}

#[cfg(test)]
#[path = "insights/answer_tests.rs"]
mod answer_tests;

/// Removing a forgotten chat's or record's copies.
pub mod forget {
    use crate::AppError;
    use serde::{Deserialize, Serialize};

    /// Long enough for a runtime to start a worker and remove a thousand files.
    pub const TIMEOUT_MS: u32 = 15_000;

    /// The runtime's answer: how many copies it removed.
    #[derive(Deserialize)]
    pub struct Forgotten {
        pub removed: u64,
    }

    /// What was forgotten, by its ID alone.
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub enum Forgot<'a> {
        Chat(&'a str),
        Record(&'a str),
    }

    /// The runtime's `reflection_forget` request, without its operation.
    #[derive(Serialize)]
    pub struct Request {
        /// Each only when it names something: a runtime from before records
        /// were named refuses the field it does not know.
        #[serde(skip_serializing_if = "Vec::is_empty")]
        chat_ids: Vec<String>,
        #[serde(skip_serializing_if = "Vec::is_empty")]
        record_ids: Vec<String>,
    }

    #[derive(Serialize)]
    #[serde(tag = "operation", rename_all = "snake_case")]
    enum Encoded<'a> {
        ReflectionForget(&'a Request),
    }

    pub fn request(forgot: Forgot<'_>) -> Request {
        let (chat_ids, record_ids) = match forgot {
            Forgot::Chat(id) => (vec![id.to_owned()], Vec::new()),
            Forgot::Record(id) => (Vec::new(), vec![id.to_owned()]),
        };
        Request {
            chat_ids,
            record_ids,
        }
    }

    /// The encoded request, for a runtime reached without the client's bridge.
    pub fn encoded(forgot: Forgot<'_>) -> Result<Vec<u8>, AppError> {
        serde_json::to_vec(&Encoded::ReflectionForget(&request(forgot)))
            .map_err(|_| AppError::internal("the reflection forget request could not be encoded"))
    }

    /// How many copies the runtime's encoded answer says it removed.
    pub fn removed(answer: &[u8]) -> Result<u64, AppError> {
        super::answer::<Forgotten>(answer, None).map(|forgotten| forgotten.removed)
    }
}
