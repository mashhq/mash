//! The read signal: how often a record was read, counted from the service's
//! usage log and so only over what that log still holds.
use rmcp::schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// Reads of one record by the group's machines. A record nobody read has
/// zero counts, and so has every record on a service that keeps no usage
/// log: `recording` and `since` tell the two apart.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Reads {
    /// Times an agent or a command asked for it: a recall, a list or a
    /// lookup. The dashboard's own reads are not counted.
    #[serde(default)]
    pub asked: u64,
    /// Times Mash's plugin hook showed it to an agent unasked.
    #[serde(default)]
    pub injected: u64,
    /// When it was last asked for, in milliseconds since the Unix epoch.
    #[serde(default)]
    pub last_asked_at: Option<i64>,
    /// When the hook last showed it.
    #[serde(default)]
    pub last_injected_at: Option<i64>,
    /// The agents that asked for it, by name.
    #[serde(default)]
    pub agents: Vec<String>,
    /// Whether the service keeps a usage log now (`[usage] record`). Absent
    /// from a service that does not say.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub recording: Option<bool>,
    /// The oldest read the log still holds for the group, in milliseconds
    /// since the Unix epoch: the counts are of reads since then. Absent when
    /// the log holds nothing.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub since: Option<i64>,
}
