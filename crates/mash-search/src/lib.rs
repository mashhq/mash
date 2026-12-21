//! Root of the `mash-search` crate: configuration, the embedding and
//! reranking models, local and shared Qdrant views, and ranking.
//!
//! An internal crate: its public items are what the rest of the workspace may
//! use, not a supported API.
// Typed async search futures include transport tracing and concurrent retrieval.
#![recursion_limit = "256"]
#![cfg_attr(windows, feature(f16))]

#[cfg(test)]
use mash_model::test_support;
use mash_model::{
    Action, AppError, ErrorKind, attachments, message_context, platform, progress, provider,
    redaction, role, scratch,
};
use mash_storage::{ingest, records, search_filter, search_query, search_results, storage};

pub mod config;
pub mod observability;
pub mod search_ranking;
pub mod semantic;
pub mod views;

/// Runs `work` on a blocking thread with the caller's progress sink, model
/// cache and tracing context.
pub async fn blocking<T: Send + 'static>(
    work: impl FnOnce() -> Result<T, AppError> + Send + 'static,
) -> Result<T, AppError> {
    spawn_blocking(work)
        .await
        .map_err(|_| AppError::internal("blocking worker failed"))?
}

/// Starts `work` on a blocking thread with the caller's progress sink, model
/// cache and tracing context, for a caller that runs several at once.
pub fn spawn_blocking<T: Send + 'static>(
    work: impl FnOnce() -> T + Send + 'static,
) -> tokio::task::JoinHandle<T> {
    let sink = progress::current_sink();
    let indexer_cache = semantic::indexer::current();
    let context = observability::ThreadContext::capture();
    tokio::task::spawn_blocking(move || {
        context.run(|| {
            semantic::indexer::on_blocking_thread(indexer_cache, || {
                progress::on_blocking_thread(sink, work)
            })
        })
    })
}
