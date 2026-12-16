//! What the server tells machines and admins about its machines: the shapes
//! of `GET /v1/status` and the admin routes, shared by the server that sends
//! them and the dashboards that read them. None of them holds a secret except
//! [`JoinAnswer::join`], which only an admin receives, once.
use serde::{Deserialize, Serialize};

/// How a machine stands with the server.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(tag = "state", rename_all = "kebab-case")]
pub enum MachineState {
    /// Listed in the operator's own configuration file.
    Configured,
    /// Its join string can still be redeemed until `expires_at`.
    Waiting {
        expires_at: u64,
    },
    /// Its join string was never redeemed and no longer can be.
    Expired,
    Joined,
    /// Its credential was removed; what it published stays until deleted.
    Removed {
        delete_requested: bool,
    },
}

#[derive(Debug, Clone, Serialize, Deserialize, schemars::JsonSchema)]
#[schemars(rename = "SharedMachine")]
pub struct MachineStatus {
    pub group_id: String,
    pub node_id: String,
    #[serde(flatten)]
    pub state: MachineState,
    /// When its current credential was made, by the server's clock.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub credential_created_at: Option<u64>,
    /// The last four characters of the stored hash of its credential: enough
    /// to tell two credentials apart, nothing to sign in with.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fingerprint: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub published: Option<Published>,
    /// A first publish still arriving.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub receiving: Option<super::status::Receiving>,
    /// Its history is being deleted once its open connections close.
    #[serde(default)]
    pub delete_waiting: bool,
    /// How far the server's search documents for what it published have
    /// caught up: missing, stale or ready, for words and for meaning. Absent
    /// when it never published or the server did not report it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub search: Option<crate::views::readiness::Artifacts>,
    /// When the machine's watcher last checked in, by the server's clock.
    /// Absent when it has not since the server started. A watcher checks in
    /// every [`HEARTBEAT_SECONDS`], so an older time means it has gone quiet.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_seen_at: Option<u64>,
    /// The operating system the machine said it runs when it last checked in.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub os: Option<Os>,
}

/// An operating system Mash runs on.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum Os {
    Macos,
    Linux,
    Windows,
}

impl Os {
    /// The system this build of Mash runs on.
    pub const fn current() -> Option<Self> {
        if cfg!(target_os = "macos") {
            Some(Self::Macos)
        } else if cfg!(target_os = "linux") {
            Some(Self::Linux)
        } else if cfg!(target_os = "windows") {
            Some(Self::Windows)
        } else {
            None
        }
    }
}

/// What a machine says when it checks in.
#[derive(Debug, Clone, Default, Serialize, Deserialize, schemars::JsonSchema)]
#[schemars(rename = "SharedCheckIn")]
pub struct CheckIn {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub os: Option<Os>,
}

/// How often a machine's watcher checks in with the server while it runs.
pub const HEARTBEAT_SECONDS: u64 = 60;

/// The server's answer to a machine checking in.
#[derive(Debug, Clone, Serialize, Deserialize, schemars::JsonSchema)]
#[schemars(rename = "SharedHeartbeat")]
pub struct Heartbeat {
    /// The server's clock, in seconds since 1970.
    pub now: u64,
    /// When to check in next, in seconds.
    pub every_seconds: u64,
}

/// A group as any of its machines may read it.
#[derive(Debug, Clone, Serialize, Deserialize, schemars::JsonSchema)]
#[schemars(rename = "SharedGroupStatus")]
pub struct GroupStatus {
    /// The server's build revision.
    pub build: String,
    /// When the server started, in seconds since 1970 by its clock.
    pub started_at: u64,
    pub now: u64,
    pub group_id: String,
    /// The server needs a restart before it accepts machines of this group.
    pub restart_needed: bool,
    pub machines: Vec<MachineStatus>,
}

/// Every machine in every group, the actions recorded, and the admin keys,
/// for an admin.
#[derive(Debug, Clone, Serialize, Deserialize, schemars::JsonSchema)]
#[schemars(rename = "SharedServerOverview")]
pub struct Overview {
    pub build: String,
    pub started_at: u64,
    pub now: u64,
    pub machines: Vec<MachineStatus>,
    /// Newest first.
    pub actions: Vec<super::admin::Action>,
    pub keys: Vec<KeyName>,
}

#[derive(Debug, Clone, Serialize, Deserialize, schemars::JsonSchema)]
pub struct KeyName {
    pub name: String,
    pub created_at: u64,
}

/// An admin's request about one machine.
#[derive(Debug, Clone, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct MachineRequest {
    /// Defaults to the server's only group.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub group_id: Option<String>,
    pub node_id: String,
    /// For a deletion: the machine's name typed again.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub confirm: Option<String>,
}

/// A new join string, shown once.
#[derive(Debug, Clone, Serialize, Deserialize, schemars::JsonSchema)]
pub struct JoinAnswer {
    /// It holds the machine's one-time secret: pass it privately.
    pub join: String,
    pub expires_in_seconds: u64,
    /// The server must restart before it accepts machines in this group.
    pub restart_needed: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, schemars::JsonSchema)]
pub struct Done {
    pub done: bool,
}

/// What one machine has published to this server.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize, schemars::JsonSchema)]
pub struct Published {
    pub instance: String,
    pub chats: u64,
    pub messages: u64,
    pub last_synced_at: Option<String>,
}
