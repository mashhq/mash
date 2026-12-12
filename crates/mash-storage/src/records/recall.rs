//! Small, explicitly scoped context packets for agent sessions.
use super::{Body, Field, Scope};
use rmcp::schemars::JsonSchema;
use serde::{Deserialize, Serialize};

pub mod index;
pub use index::{Format, Index, Line};

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Request {
    pub scope: Scope,
    pub query: Option<String>,
    /// Exact project-relative path; never a basename or a host path.
    pub file: Option<String>,
    #[serde(default)]
    pub include_personal: bool,
    #[serde(default)]
    pub include_review: bool,
    pub limit: Option<usize>,
    pub byte_budget: Option<usize>,
    /// `group` (the default) recalls repository and personal records saved on
    /// every machine in the group; `this` only this machine's. Local-project
    /// and chat records always come from this machine, whose paths and chats
    /// they name.
    #[serde(default, skip_serializing_if = "Machines::is_group")]
    pub machines: Machines,
    /// `records` (the default) returns whole records; `index` one short line
    /// for each established record in force, for the start of a session.
    #[serde(default, skip_serializing_if = "Format::is_records")]
    pub format: Format,
}

/// Which machines' records a recall reads.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Machines {
    #[default]
    Group,
    This,
}

impl Machines {
    pub const fn is_group(&self) -> bool {
        matches!(self, Self::Group)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Status {
    Current,
    Candidate,
    StaleEvidence,
    Inactive,
}

#[derive(Debug, Serialize, Deserialize, JsonSchema)]
pub struct Item {
    /// The machine that saved the record; read it with `get_record` and this
    /// `node_id`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub node_id: Option<String>,
    /// Other machines holding a record of the same kind with the same
    /// statement, collapsed into this one.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub also_on: Vec<String>,
    pub id: String,
    pub owner: String,
    pub scope: Scope,
    pub revision: i64,
    pub body: Body,
    pub status: Status,
    pub conflicted: bool,
    pub confirmations: u32,
    pub last_confirmed_at: Option<i64>,
    pub score: u32,
    /// Since when the statement holds (Unix ms): its effective time, else its
    /// earliest cited message.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub valid_from: Option<i64>,
    /// When it stopped holding: its successor's effective time, or when it was
    /// superseded or withdrawn. Only inactive records have one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub valid_until: Option<i64>,
    /// The agent whose chat first supports the record.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub agent: Option<crate::provider::Provider>,
    /// With a query: where its words were found.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub matched: Vec<Field>,
}

#[derive(Debug, Serialize, Deserialize, JsonSchema)]
pub struct Response {
    pub records: Vec<Item>,
    pub scanned: usize,
    /// More records may exist outside the bounded candidate scan.
    pub scan_limited: bool,
    /// Relevant results were omitted to respect the result or byte limit.
    pub truncated: bool,
    /// The machine that asked; records with another `node_id` were saved
    /// elsewhere in the group.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub local_node: Option<String>,
    /// The lines of a `format: index` recall, which returns no `records`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub index: Option<Index>,
    /// The project the scope belongs to. Its records are recalled whichever
    /// of its addresses or folders they were saved under; each keeps its own
    /// `scope`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub project: Option<crate::projects::Reference>,
}
