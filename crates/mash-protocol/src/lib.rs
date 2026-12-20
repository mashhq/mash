//! Root of the `mash-protocol` crate: what Mash's clients and its service
//! share. It holds the service API's wire types, the authenticated service
//! client, the node's bounded upload queue and its delivery, shared
//! retrieval over the search index, and the analytics query language (the
//! query builder and the SQL checker). The PostgreSQL store that answers the
//! API is `mash-history`, which only the service depends on.
//!
//! An internal crate: its public items are what the rest of the workspace may
//! use, not a supported API.
// Typed async search futures include transport tracing and concurrent retrieval.
#![recursion_limit = "256"]

#[cfg(test)]
use mash_model::test_support;
use mash_model::{
    AppError, ErrorKind, attachments, message_context, platform, progress, provider, redaction,
    role, tools,
};
use mash_search::{blocking, config, observability, search_ranking, semantic, views};
use mash_storage::{
    chat_catalog, history_query, ingest, projects, records, search_filter, search_query,
    search_results, storage,
};

/// The history database schema this release's service installs: its newest
/// migration, which `mash-history` checks this agrees with. Clients report
/// it (`mash --version`, the MCP contract) without the history store.
pub const POSTGRES_SCHEMA: i64 = 60;

pub mod analytics;
pub mod connectors;
pub mod delivery;
pub mod insights;
pub mod openapi;
pub mod shared;
pub mod usage;
