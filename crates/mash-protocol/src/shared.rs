//! Authenticated service transport and replayable search views.
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

// Full-history upload, validation and staging share one bounded request budget.
// Keep interactive client deadlines separate so ordinary search falls back promptly.
const BULK_TIMEOUT: std::time::Duration = std::time::Duration::from_mins(30);

use crate::views::retrieval::EXACT_SEARCH_BUDGET_ERROR;

pub mod activity;
pub mod admin_key;
pub mod attachments;
pub mod client;
pub mod connection;
pub mod exact;
pub mod join;
pub mod lexical_manifest;
pub mod manage;
mod output;
pub mod protocol;
use crate::views::qdrant::Settings as GroupView;
pub mod retrieval;
pub mod reuse;
pub mod server;
use crate::ingest::revision;
mod words;
pub use mash_storage::shared::validation;
pub mod views_manifest;

pub use client::events;
pub use client::freshness;
#[cfg(any(test, feature = "test-support"))]
pub use client::query_with_token;
pub use client::{
    catalog, chapters, chat_page, fingerprints, get_record, list_chats, list_records, query,
    references, view,
};
pub use exact::search as search_exact;
pub use output::FreshnessSummary;
pub use retrieval::prepare_candidates;
pub use retrieval::{SearchOutcome, require_dense, search};
pub use words::{finish_words, search_lexical, search_typing, word_request};

/// Duplicate-history report across the group, keyed by canonical chat
/// fingerprint. Fingerprints are content hashes; no plaintext is exposed.
#[derive(Debug, Clone, Deserialize, Serialize, schemars::JsonSchema)]
pub struct FingerprintReport {
    /// Chat identifiers that appear with the same fingerprint in more
    /// than one node.
    pub duplicated_chats: u64,
    /// Extra copies beyond the first, per duplicated chat.
    pub redundant_copies: u64,
    /// Messages carried by those redundant copies.
    pub redundant_messages: u64,
    /// Approximate duplicated vector storage in Qdrant (f32 per message at the
    /// group's embedding width). Text and index overhead are excluded.
    pub duplicate_vector_bytes: u64,
    pub nodes: Vec<NodeFingerprintSummary>,
}

#[derive(Debug, Clone, Deserialize, Serialize, schemars::JsonSchema)]
pub struct NodeFingerprintSummary {
    pub node_id: String,
    pub chats: u64,
    pub duplicated: u64,
}

/// Baseline coverage for one node, read from the transfer catalog.
#[derive(Debug, Clone, Deserialize, Serialize, schemars::JsonSchema)]
pub struct BaselineCoverage {
    pub id: String,
    pub state: String,
    pub covered: u64,
    pub total: u64,
}

#[derive(Debug, Deserialize, Serialize, schemars::JsonSchema)]
pub struct Freshness {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub activity: Option<activity::Report>,
    /// Most recent progressive baseline for the node, if one was started.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub baseline: Option<BaselineCoverage>,
    pub group_id: String,
    /// Configured group members with no retained publication. None means the
    /// responding service did not supply its configured membership scope.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub unpublished_nodes: Option<Vec<String>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub group_views: Option<Box<GroupView>>,
    pub nodes: Vec<NodeFreshness>,
}

/// A machine's sources whose stored history an earlier release's reading
/// rules produced. Its coverage stays unverified until `mash index` reads
/// them again with this release's rules.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize, schemars::JsonSchema)]
pub struct Reread {
    /// Sources read by an earlier release.
    pub sources: u64,
    /// Every source the machine has contributed.
    pub total: u64,
    /// The sources read by an earlier release, by agent: only the agents
    /// whose reading changed. Empty from a service that does not say.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub agents: BTreeMap<crate::provider::Provider, u64>,
}

#[derive(Debug, Deserialize, Serialize, schemars::JsonSchema)]
pub struct NodeFreshness {
    /// None means the service did not report artifact publication states.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub artifacts: Option<crate::views::readiness::Artifacts>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lexical_manifest: Option<lexical_manifest::Manifest>,
    #[serde(default)]
    pub lexical_current: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub views_manifest: Option<views_manifest::Manifest>,
    #[serde(default)]
    pub views_current: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub history_state: Option<revision::State>,
    /// Retained source-node certificate, not the server-owned canonical revision.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source_coverage: Option<crate::ingest::certificate::Certificate>,
    /// Absent when every source was read by this release's rules, or when
    /// the service is older and does not say.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reread: Option<Reread>,
    pub node_id: String,
    /// The durable upload identity that owns this machine's history.
    pub instance: String,
    pub revision: i64,
    pub last_synced_at: Option<String>,
    pub last_updated_at: Option<String>,
    pub chats: i64,
    pub messages: i64,
}

#[cfg(test)]
mod tests;
