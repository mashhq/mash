//! Vocabulary shared by every Mash crate: roles, providers, tool activity,
//! attachments, credential masking, platform helpers and the typed error.
//!
//! An internal crate: its public items are what the rest of the workspace may
//! use, not a supported API.

pub mod assistant_tools;
pub mod attachments;
pub mod build;
pub mod caller;
pub mod chat_start;
pub mod database_error;
pub mod diagnostics;
mod error;
pub mod file_lock;
pub mod lines;
pub mod message_context;
pub mod message_origin;
pub mod output;
pub mod platform;
pub mod plugin_skills;
pub mod program;
pub mod progress;
pub mod project;
pub mod provenance;
pub mod provider;
pub mod redaction;
pub mod references;
pub mod role;
pub mod scratch;
pub mod service_protocol;
pub mod test_support;
pub mod tools;
pub mod topic_icon;

pub use error::{Action, AppError, ErrorBody, ErrorKind, TransactionAbort};
