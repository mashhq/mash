//! Explicit cache eviction reuses admission; canonical forget separately drains writers.
mod input;
#[cfg(test)]
mod tests;

use super::{Work, sections, store};
use crate::{
    ApiError,
    insights::{analysis, budget, dispatch},
};
pub(in crate::insights) use input::{Input, decode};
use std::{
    collections::BTreeSet,
    path::Path,
    sync::{Arc, atomic::AtomicBool},
    time::Instant,
};
use tokio::sync::OwnedSemaphorePermit;

/// This request already owns one slot. Acquiring the whole pool here would
/// deadlock two concurrent requests. Canonical mutation cleanup owns no slot
/// and drains the pool in `forget::run` before invoking the same stores.
pub(in crate::insights) async fn run(
    input: Input,
    reports: Option<&Path>,
    group: &str,
    permit: OwnedSemaphorePermit,
    deadline: Instant,
    cancelled: Arc<AtomicBool>,
) -> Result<Vec<u8>, ApiError> {
    let directory = reports.map(|root| root.join(blake3::hash(group.as_bytes()).to_hex().as_str()));
    let result = dispatch::task(
        permit,
        deadline.saturating_duration_since(Instant::now()),
        move || {
            execute(
                &input,
                directory.as_deref(),
                &Work {
                    deadline,
                    cancelled: &cancelled,
                    max_bytes: budget::DECODED_BYTES,
                },
            )
        },
    )
    .await?;
    Ok(result.map_or_else(dispatch::deadline, |(answer, _permit)| answer))
}

fn execute(input: &Input, directory: Option<&Path>, work: &Work<'_>) -> Vec<u8> {
    let result = (|| {
        work.check().map_err(work_error)?;
        let Some(directory) = directory else {
            return Ok(0);
        };
        let remaining = work
            .max_bytes
            .checked_sub(input.retained())
            .ok_or_else(|| work_error(analysis::topics::Error::Budget))?;
        let work = Work {
            max_bytes: remaining,
            ..*work
        };
        let chats: BTreeSet<_> = input.chats.iter().map(String::as_str).collect();
        let records: BTreeSet<_> = input.records.iter().map(String::as_str).collect();
        let reflections =
            store::forget(directory, &chats, &records, &work).map_err(|error| match error {
                store::Error::Work(error) => work_error(error),
                store::Error::LockTimeout => busy(),
                _ => unavailable(),
            })?;
        let sections =
            sections::storage::forget(directory, &chats, &records, &work).map_err(|error| {
                match error {
                    sections::storage::StorageError::Work(error) => work_error(error),
                    sections::storage::StorageError::LockTimeout => busy(),
                    _ => unavailable(),
                }
            })?;
        reflections.checked_add(sections).ok_or_else(unavailable)
    })();
    match result {
        Err(error) => error,
        Ok(removed) => {
            #[derive(serde::Serialize)]
            struct Result {
                kind: &'static str,
                removed: u64,
            }
            #[derive(serde::Serialize)]
            struct Success {
                ok: bool,
                result: Result,
            }
            serde_json::to_vec(&Success {
                ok: true,
                result: Result {
                    kind: "reflection_forget_result",
                    removed,
                },
            })
            .unwrap_or_else(|_| unavailable())
        }
    }
}

fn work_error(error: analysis::topics::Error) -> Vec<u8> {
    analysis::work_failure(error, dispatch::Code::Deadline)
}
fn busy() -> Vec<u8> {
    dispatch::failure(
        dispatch::Code::ReportsBusy,
        "Saved reflection storage is busy.",
    )
}
fn unavailable() -> Vec<u8> {
    dispatch::failure(
        dispatch::Code::ReportsUnavailable,
        "Saved reflection copies could not be removed.",
    )
}
