//! Canonical history, memory and search contracts shared by Mash components.
//!
//! An internal crate: its public items are what the rest of the workspace may
//! use, not a supported API.
use mash_model::{
    AppError, ErrorKind, attachments, message_context, provider, redaction, role, tools,
};

/// Canonical chat models and native agent adapters.
pub use mash_ingest as ingest;

pub mod chat_catalog;
pub mod history_query;
pub mod projects;
pub mod records;
pub mod search_filter;
pub mod search_query;
pub mod search_results;
pub mod storage;
pub mod subagents;

/// Canonical identity and conflict validation.
pub mod shared {
    pub mod validation;
}

/// View-side types that search hits and published documents are made of.
pub mod views {
    pub mod candidates;
    pub mod documents;
    pub mod exact;
    pub mod matching;
}
