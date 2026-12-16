//! Root of the `mash-history` crate: the Mash service's canonical history in
//! PostgreSQL. It holds the schema and its migrations, the store that commits
//! canonical history and synchronizes the search views, chapters, and the execution of
//! analytical queries. Only the service depends on it; clients reach history
//! through `mash-protocol`.
//!
//! An internal crate: its public items are what the rest of the workspace may
//! use, not a supported API.
// Typed async search futures include transport tracing and concurrent retrieval.
#![recursion_limit = "256"]

use mash_model::{
    AppError, ErrorKind, attachments, message_context, provider, redaction, role, tools,
};
#[cfg(test)]
use mash_protocol::delivery;
use mash_protocol::shared;
#[cfg(test)]
use mash_search::semantic;
use mash_search::{blocking, config, views};
#[cfg(test)]
use mash_storage::search_filter;
use mash_storage::{
    chat_catalog, history_query, ingest, projects, records, search_results, storage,
};

pub mod chapters;
pub mod history;
/// The tests that publish through the store to a real Qdrant.
#[cfg(test)]
mod qdrant {
    mod tests;
}
pub mod store;
