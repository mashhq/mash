//! Retained history counts and observed message time bounds.
use serde::{Deserialize, Serialize};

#[derive(Debug, Deserialize, Serialize, schemars::JsonSchema)]
pub struct Retained {
    pub chats: u64,
    pub messages: u64,
    /// Observed message bounds in Unix milliseconds, not a completeness interval.
    pub earliest_message_at: Option<i64>,
    pub latest_message_at: Option<i64>,
}
