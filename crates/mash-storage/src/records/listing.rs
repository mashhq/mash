//! What a caller asks when listing or reading records, and a page of the
//! answer.
use rmcp::schemars::{self, JsonSchema};
use serde::{Deserialize, Serialize};

use super::{Kind, Lifecycle, Record, Review, Scope};

#[derive(Debug, Clone, Default, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "each is an independent switch of the list request's wire form"
)]
pub struct List {
    #[serde(default)]
    pub shared: bool,
    pub node_id: Option<String>,
    pub cursor: Option<Cursor>,
    pub scope: Option<Scope>,
    pub query: Option<String>,
    /// With `query`: find its words in the statement, reason or quotes
    /// instead of the exact phrase in the statement, and order by relevance
    /// instead of newest first. Each record then says where it `matched`.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub ranked: bool,
    pub kind: Option<Kind>,
    pub state: Option<Lifecycle>,
    pub review: Option<Review>,
    /// Records citing this chat in any retained revision, regardless of scope.
    pub chat: Option<String>,
    /// Records whose first supporting chat was with this agent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub agent: Option<crate::provider::Provider>,
    /// Records that held at this time (Unix ms): those whose `valid_from` is
    /// at or before it and whose `valid_until` is after it or absent. Ones
    /// superseded or withdrawn since are included, as they read now; ones
    /// whose start is unknown are not.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(range(min = 0))]
    pub as_of: Option<i64>,
    /// Records citing any of these chats, at most 50, like `chat`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    #[schemars(length(max = 50))]
    pub chats: Vec<String>,
    #[serde(default)]
    pub include_inactive: bool,
    #[serde(default)]
    #[schemars(range(max = 100_000))]
    pub offset: usize,
    #[schemars(range(min = 1, max = 100))]
    pub limit: Option<usize>,
    /// Add each record's `reads`: how often it was asked for or shown.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub reads: bool,
    /// Records the agent in this chat asked for or was given at its start,
    /// on any machine. With `reads`, the counts are of that chat's reads.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub recalled_in: Option<Recalled>,
}

/// A chat whose reads of records are wanted, by its ID and machine.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Recalled {
    pub chat: String,
    /// The chat's machine; the caller's when absent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub node_id: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct Page {
    pub records: Vec<Record>,
    pub next_offset: Option<usize>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub next_cursor: Option<Cursor>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Cursor {
    pub node_id: String,
    pub offset: usize,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Get {
    pub id: String,
    #[serde(default)]
    pub history: bool,
    pub node_id: Option<String>,
    /// Continue history strictly before the returned revision cursor.
    pub before_revision: Option<i64>,
    /// History page size, default 8, maximum 20.
    pub limit: Option<usize>,
    #[serde(default)]
    pub link_offset: usize,
    /// Add the record's `reads`: how often it was asked for or shown.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub reads: bool,
}
