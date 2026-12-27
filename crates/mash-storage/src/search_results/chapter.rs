//! The chapter a matching message falls in. The service attaches one only
//! when it found the chat's chapters recently and still holds them for the
//! chat as it is now; search never finds chapters itself, so most hits carry
//! none.
use rmcp::schemars;
use serde::{Deserialize, Serialize};

/// Where a match sits among its chat's chapters: the places the chat moved
/// on, known by position and start.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize, schemars::JsonSchema)]
pub struct MatchChapter {
    /// Its position among the chat's chapters, counting from 1.
    pub number: u64,
    /// How many chapters the chat has.
    pub count: u64,
    /// Its first message, where reading it starts.
    pub message_id: String,
    /// When its first message was written, in milliseconds since the epoch.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub started_at: Option<i64>,
}
