//! The user supervisors Mash drives services through, and what they report.
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Supervisor {
    SystemdUser,
    LaunchAgent,
    ScheduledTask,
}

/// What the supervisor reports about the installed service.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ServiceState {
    /// The supervisor has no such service.
    NotInstalled,
    Running,
    Starting,
    Stopped,
    /// The supervisor gave up after it exited with an error.
    Failed,
    /// The supervisor could not be asked.
    Unknown,
}

impl ServiceState {
    pub fn is_active(self) -> bool {
        matches!(self, Self::Running | Self::Starting)
    }
}
