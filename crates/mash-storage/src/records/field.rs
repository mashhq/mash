//! Where in a record a query's words were found.
use rmcp::schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// A part of a record that full-text ranking reads, strongest first.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
#[schemars(rename = "RecordField")]
pub enum Field {
    Statement,
    Rationale,
    /// A quote the record cites from a chat.
    Quote,
}
