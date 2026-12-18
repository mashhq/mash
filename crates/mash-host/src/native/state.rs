//! What the owner of a service without containers says about itself: a small
//! file `mash services start`, `mash services stop` and `mash doctor` read.
use super::layout::Layout;
use serde::{Deserialize, Serialize};

/// The programs the owner runs, in the order it starts them. It stops them
/// in the reverse order.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Child {
    Postgres,
    Qdrant,
    /// Historical state only, so an earlier owner can be stopped safely.
    /// Never appears in ORDER or a new launch plan.
    Insights,
    Server,
}

impl Child {
    /// The server is last to start and first to stop: it is the only one
    /// that calls the others. Stopping it first lets the requests it is
    /// answering end before the database and search index go away, and
    /// nothing calls those afterwards.
    pub(super) const ORDER: [Self; 3] = [Self::Postgres, Self::Qdrant, Self::Server];

    /// Its name in the state file and of its log.
    pub(super) const fn name(self) -> &'static str {
        match self {
            Self::Postgres => "postgres",
            Self::Qdrant => "qdrant",
            Self::Insights => "insights",
            Self::Server => "server",
        }
    }

    pub(super) const fn title(self) -> &'static str {
        match self {
            Self::Postgres => "PostgreSQL",
            Self::Qdrant => "Qdrant",
            Self::Insights => "The Mash Insights runtime",
            Self::Server => "The Mash server",
        }
    }
}

/// The loopback ports the programs listen on.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Ports {
    pub(super) server: u16,
    pub(super) postgres: u16,
    pub(super) qdrant: u16,
    pub(super) qdrant_grpc: u16,
    /// The Insights runtime's, when the owner runs one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) insights: Option<u16>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Phase {
    /// Not started yet: the programs before it come first.
    Waiting,
    Running,
    /// It exited and is started again after a pause.
    Restarting,
    /// It exited too often in a short time; the owner stopped starting it.
    Failed,
    Stopped,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct ChildState {
    pub(super) child: Child,
    pub(super) phase: Phase,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) pid: Option<u32>,
    /// How often the owner started it again after it exited.
    pub(super) restarts: u32,
    /// Why it last exited or could not be started.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) last_error: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct State {
    /// The Mash release the owner belongs to.
    pub(super) version: String,
    /// The owner's own process.
    pub(super) pid: u32,
    pub(super) ports: Ports,
    pub(super) children: Vec<ChildState>,
}

impl State {
    /// Old state can be decoded to stop its owner, but not reused when that
    /// owner still runs the removed Python writer, even at the same version.
    pub(super) fn reusable(&self, version: &str, ports: Ports) -> bool {
        self.version == version
            && self.ports == ports
            && self.failure().is_none()
            && self
                .children
                .iter()
                .map(|child| child.child)
                .eq(Child::ORDER)
    }
    /// A state for an owner that runs `children`, none started yet.
    pub(super) fn new(version: &str, ports: Ports, children: &[Child]) -> Self {
        Self {
            version: version.to_owned(),
            pid: std::process::id(),
            ports,
            children: children
                .iter()
                .map(|&child| ChildState {
                    child,
                    phase: Phase::Waiting,
                    pid: None,
                    restarts: 0,
                    last_error: None,
                })
                .collect(),
        }
    }

    pub(crate) fn read(layout: &Layout) -> Option<Self> {
        serde_json::from_slice(&std::fs::read(layout.state()).ok()?).ok()
    }

    /// Replace the file in one step, so a reader never sees half of it.
    pub(super) fn write(&self, layout: &Layout) -> std::io::Result<()> {
        let text = serde_json::to_string_pretty(self).map_err(std::io::Error::other)?;
        let staged = layout.root.join("state.json.new");
        crate::platform::write_private(&staged, &text, 0o600)?;
        std::fs::rename(staged, layout.state())
    }

    pub(super) fn child(&self, child: Child) -> Option<&ChildState> {
        self.children.iter().find(|state| state.child == child)
    }

    /// The first program the owner gave up on, and why.
    pub(crate) fn failure(&self) -> Option<(Child, String)> {
        self.children
            .iter()
            .find(|state| state.phase == Phase::Failed)
            .map(|state| (state.child, state.last_error.clone().unwrap_or_default()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn historical_python_owner_decodes_but_is_never_reused_or_scheduled() {
        let ports = Ports {
            server: 8787,
            postgres: 5999,
            qdrant: 6999,
            qdrant_grpc: 7999,
            insights: None,
        };
        let current = State::new("same-version", ports, &Child::ORDER);
        assert!(current.reusable("same-version", ports));
        let old = State::new(
            "same-version",
            ports,
            &[
                Child::Postgres,
                Child::Qdrant,
                Child::Insights,
                Child::Server,
            ],
        );
        let old: State = serde_json::from_slice(&serde_json::to_vec(&old).unwrap()).unwrap();
        assert_eq!(old.pid, std::process::id());
        assert!(old.child(Child::Insights).is_some());
        assert!(!old.reusable("same-version", ports));
        assert_eq!(
            Child::ORDER,
            [Child::Postgres, Child::Qdrant, Child::Server]
        );
    }
}
