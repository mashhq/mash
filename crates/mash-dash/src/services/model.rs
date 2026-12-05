use super::config::Kind;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, Deserialize, Serialize, PartialEq, Eq, schemars::JsonSchema)]
#[serde(rename_all = "snake_case")]
#[schemars(rename = "ServiceState")]
pub(super) enum State {
    Healthy,
    Degraded,
    Stopped,
    Failed,
    Unknown,
}

#[derive(Debug, Clone, Copy, Deserialize, Serialize, PartialEq, Eq, schemars::JsonSchema)]
#[serde(rename_all = "snake_case")]
#[schemars(rename = "ServiceAction")]
pub(crate) enum Action {
    Start,
    Stop,
    Restart,
    // Not a supervisor action: runs `mash init --yes --no-index` on the
    // machine so its agents get the plugin of the installed Mash. Its target
    // is the machine's agent plugins, never a configured service. (A doc
    // comment here would turn the schema's flat enum into a `oneOf`.)
    ReinstallPlugin,
}

#[derive(Debug, Clone, Deserialize, Serialize, schemars::JsonSchema)]
pub(super) struct Compatibility {
    pub running_build: String,
    pub observer_build: String,
    pub state: State,
    pub blocked: String,
    pub next_step: String,
}

#[derive(Debug, Clone, Deserialize, Serialize, schemars::JsonSchema)]
pub(super) struct Service {
    pub id: String,
    pub name: String,
    pub kind: Kind,
    pub state: State,
    pub summary: String,
    pub checked_at: u64,
    pub pid: Option<u32>,
    pub actions: Vec<Action>,
    pub control_note: String,
    pub diagnostics: Vec<Diagnostic>,
    pub compatibility: Option<Compatibility>,
    pub logs_available: bool,
    pub control_revision: Option<String>,
}

#[derive(Debug, Clone, Deserialize, Serialize, schemars::JsonSchema)]
pub(super) struct Diagnostic {
    pub label: String,
    pub value: String,
}

#[derive(Debug, Clone, Deserialize, Serialize, schemars::JsonSchema)]
pub(super) struct Machine {
    pub id: String,
    pub platform: String,
    pub checked_at: u64,
    pub reachable: bool,
    pub services: Vec<Service>,
    pub warnings: Vec<String>,
}

pub(super) fn now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}

pub(super) fn compatibility(build: &str) -> Compatibility {
    let current = build == crate::build_revision();
    Compatibility {
        running_build: build.into(),
        observer_build: crate::build_revision().into(),
        state: if current {
            State::Healthy
        } else {
            State::Degraded
        },
        blocked: String::new(),
        next_step: if current {
            "Using the installed build."
        } else {
            "Reconnect the agent or restart the watcher to use the installed build."
        }
        .into(),
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn services_report_build_difference_without_claiming_schema_compatibility() {
        assert_eq!(
            super::compatibility(crate::build_revision()).state,
            super::State::Healthy
        );
        assert_eq!(
            super::compatibility("different").state,
            super::State::Degraded
        );
    }
}
