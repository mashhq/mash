//! Moving records to another scope: "these belong somewhere else". Always
//! two steps: a preview that names exactly what would move, and a confirm
//! that names the preview. A move writes a new revision, which keeps the
//! scope it moved from, so moving back undoes it. Records any machine of
//! the group saved move to an address or to the person; a folder or a chat
//! is one machine's, so only that machine's records move there.
use super::{Kind, Scope};
use rmcp::schemars::{self, JsonSchema};
use serde::{Deserialize, Serialize};

/// The most records one move takes.
pub const LIMIT: usize = 256;

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(rename = "RecordMoveRequest")]
pub struct Request {
    /// These records, by ID, whichever machine saved them.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    #[schemars(length(max = 256))]
    pub ids: Vec<String>,
    /// Records saved under this scope, or under any address or folder of
    /// the project it belongs to. Give `ids`, `from` or both.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub from: Option<Scope>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kind: Option<Kind>,
    /// Records saved, as they read now, at or after this time (Unix ms).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(range(min = 0))]
    pub after: Option<i64>,
    /// And before this time.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(range(min = 0))]
    pub before: Option<i64>,
    /// The scope they move to.
    pub to: Scope,
    /// The `revision` of the preview being confirmed. Without it nothing
    /// moves and the answer is the preview.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub confirm: Option<String>,
}

/// One record a move selects, as it is before the move.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[schemars(rename = "RecordMoveSelected")]
pub struct Selected {
    /// The machine that saved it.
    pub node_id: String,
    pub id: String,
    pub kind: Kind,
    pub scope: Scope,
    pub revision: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[schemars(rename = "RecordMoved")]
pub struct Response {
    pub to: Scope,
    /// What the move selects.
    pub records: Vec<Selected>,
    pub decisions: usize,
    pub preferences: usize,
    pub notes: usize,
    /// Records the selection also matches that another machine saved, when
    /// the target is a folder or a chat of the calling machine. They stay.
    #[serde(default)]
    pub elsewhere: usize,
    /// Names exactly this selection and target: pass it as `confirm`.
    pub revision: String,
    /// True once the records have moved; false for a preview.
    pub moved: bool,
}
