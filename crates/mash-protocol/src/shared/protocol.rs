use serde::{Deserialize, Serialize};
pub mod annotations;
pub mod archive;
pub mod assistant;
pub mod chapters;
pub mod coverage;
pub mod graph;
pub mod questions;
pub mod references;
pub mod topics;
pub mod wording;

pub use crate::views::retrieval::Candidates;
pub use crate::views::retrieval::Search;
pub use crate::views::retrieval::{Document, valid_vector};
pub use mash_storage::views::documents::{ChatRecord, MessageRecord, Tombstone};

/// Sent with every request by clients that read subagent markers in shared
/// catalogue rows. Older clients reject the fields they do not know there, so
/// the server sends markers and counts only to clients that send this.
pub const SUBAGENT_MARKERS_HEADER: &str = "x-mash-subagent-markers";

/// Service refusal when a searched node's dense views cannot serve the request.
pub const SEARCH_INDEX_STALE: &str = "the search index is stale, incomplete or incompatible; restart mash-server with --replay-views to rebuild it from retained history";

/// One node's committed publication, as `/v1/events` tells listening
/// dashboards about it. It names chats and never carries their text.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize, schemars::JsonSchema)]
pub struct NodeChange {
    /// The node whose history changed.
    pub node: String,
    /// That node's history revision after the change.
    pub revision: i64,
    /// Chats added, changed or removed. Empty when `all` is set.
    pub chats: Vec<String>,
    /// Too many chats changed to name: reread everything from this node.
    pub all: bool,
    /// Whether the node's memories may have changed.
    #[serde(default)]
    pub records: bool,
}

#[cfg(any(test, feature = "test-support"))]
#[derive(Debug, PartialEq, Eq, Deserialize, Serialize)]
pub struct NodeState {
    /// Changes on every committed publication, independently of the source counter.
    /// Empty before the first publication.
    #[serde(default)]
    pub publication_version: String,
    #[serde(default)]
    pub views_build: crate::views::config::Build,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub history_state: Option<super::revision::State>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source_coverage: Option<crate::ingest::certificate::Certificate>,
    pub instance: Option<String>,
    pub revision: i64,
    pub tombstones: Vec<Tombstone>,
}

#[derive(Debug, Deserialize, Serialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(rename = "ViewRequest")]
pub struct View {
    pub node_id: String,
    pub id: String,
    pub context: u32,
    #[serde(
        default,
        skip_serializing_if = "crate::storage::MessageContent::is_canonical"
    )]
    pub content: crate::storage::MessageContent,
}

#[derive(Debug, Deserialize, Serialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ChatPage {
    pub node_id: String,
    pub chat_id: String,
    pub offset: u32,
    pub limit: u32,
}

/// A bounded search-only batch; the explicit view API retains larger radii.
#[derive(Debug, Deserialize, Serialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Contexts {
    pub anchors: Vec<View>,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(tag = "status", rename_all = "kebab-case", deny_unknown_fields)]
pub enum ContextResult {
    Complete {
        index: usize,
        messages: Vec<crate::storage::Message>,
    },
    Failed {
        index: usize,
        error: crate::AppError,
    },
}

impl ContextResult {
    pub(super) const fn index(&self) -> usize {
        match self {
            Self::Complete { index, .. } | Self::Failed { index, .. } => *index,
        }
    }
}

/// Canonical transcript messages with their position in the complete chat.
#[derive(Debug, Deserialize, Serialize, schemars::JsonSchema)]
pub struct HistoryWindow {
    pub chat: Option<crate::storage::ChatWindow>,
    pub messages: Vec<crate::storage::Message>,
}

#[derive(Debug, Deserialize, Serialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Forget {
    pub id: String,
    pub node_id: Option<String>,
}

#[derive(Debug, Deserialize, Serialize, schemars::JsonSchema)]
pub struct ForgetResult {
    pub id: String,
    pub forgotten: bool,
    pub revision: i64,
}
