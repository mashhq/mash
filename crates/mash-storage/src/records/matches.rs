use super::{Body, Review, Scope};
use rmcp::schemars::JsonSchema;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Request {
    pub scope: Scope,
    pub body: Body,
}

#[derive(Debug, Serialize, Deserialize, JsonSchema)]
pub struct Match {
    /// The machine that holds it: matches come from every machine of the
    /// group.
    #[serde(default)]
    pub node_id: String,
    pub id: String,
    pub revision: i64,
    pub statement: String,
    /// Equal interpretation fields; recording-agent attribution is excluded.
    pub exact: bool,
    pub current: bool,
    pub review: Review,
    pub evidence_current: bool,
    pub overlap_percent: u32,
}

#[derive(Debug, Serialize, Deserialize, JsonSchema)]
pub struct Response {
    pub suggestions: Vec<Match>,
    pub scan_limited: bool,
    pub truncated: bool,
}

/// A current record on a machine of the group, in the same project (or both
/// personal) and of the same kind as a record just saved, about the same
/// subject but not saying the same: it may conflict. Mash suggests it and
/// links nothing.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[schemars(rename = "RecordMayConflict")]
pub struct MayConflict {
    /// The machine that holds it.
    pub node_id: String,
    pub id: String,
    pub revision: i64,
    pub statement: String,
    /// When its current revision was saved (Unix ms).
    pub saved_at: i64,
    /// How many of the two statements' subject words they share, as a
    /// percentage of the words either has.
    pub overlap_percent: u32,
    /// The suggestion in one line: `This may conflict with "…" (date,
    /// machine).`
    pub note: String,
}

impl MayConflict {
    /// The suggestion's line, its date the UTC day it was saved.
    pub fn note(statement: &str, saved_at: i64, node: &str) -> String {
        let day = jiff::Timestamp::from_millisecond(saved_at).map_or_else(
            |_| String::new(),
            |moment| moment.strftime("%Y-%m-%d").to_string(),
        );
        format!("This may conflict with \"{statement}\" ({day}, {node}).")
    }
}
