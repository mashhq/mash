//! What the owner of a service without containers says about itself: a small
//! file `mash services start`, `mash services stop` and `mash doctor` read.
use super::layout::Layout;
use serde::{Deserialize, Serialize};

/// The programs the owner runs, in the order it starts them. It stops them
/// in the reverse order.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(in crate::core::stack) enum Child {
    Postgres,
    Qdrant,
    /// The Mash Insights runtime, once `mash insights install` installed it.
    Insights,
    Server,
}

impl Child {
    /// The server is last to start and first to stop: it is the only one
    /// that calls the others. Stopping it first lets the requests it is
    /// answering end before the database, the search index and the Insights
    /// runtime they use go away, and nothing calls those afterwards.
    pub(super) const ORDER: [Self; 4] =
        [Self::Postgres, Self::Qdrant, Self::Insights, Self::Server];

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
pub(in crate::core::stack) struct Ports {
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
pub(in crate::core::stack) enum Phase {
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
pub(in crate::core::stack) struct ChildState {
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
pub(in crate::core::stack) struct State {
    /// The Mash release the owner belongs to.
    pub(super) version: String,
    /// The owner's own process.
    pub(super) pid: u32,
    pub(super) ports: Ports,
    pub(super) children: Vec<ChildState>,
}

impl State {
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

    pub(in crate::core::stack) fn read(layout: &Layout) -> Option<Self> {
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
    pub(in crate::core::stack) fn failure(&self) -> Option<(Child, String)> {
        self.children
            .iter()
            .find(|state| state.phase == Phase::Failed)
            .map(|state| (state.child, state.last_error.clone().unwrap_or_default()))
    }
}
