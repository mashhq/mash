//! Typed responses and their completion state.
use super::{
    ConfigurationStatus, Deserialize, LocalArtifacts, PathBuf, Response, Serialize, semantic,
    shared,
};
#[derive(Debug, Serialize)]
pub struct IndexResponse {
    pub(in crate::core) views: Option<crate::views::manifest::Manifest>,
    pub(in crate::core) rebuild_local_views: bool,
    pub(in crate::core) silver: crate::silver::certificate::Certificate,
    pub(in crate::core) indexed_chats: u64,
    pub(in crate::core) indexed_messages: u64,
    pub(in crate::core) searchable_messages: u64,
    pub(in crate::core) scanned_files: u64,
    pub(in crate::core) malformed_records: u64,
    pub(in crate::core) record_diagnostics: crate::silver::diagnostics::Diagnostics,
    pub(in crate::core) changed_messages: u64,
    pub(in crate::core) removed_messages: u64,
    pub(in crate::core) unchanged_sources: u64,
    pub(in crate::core) checkpoint_skipped_sources: u64,
    pub(in crate::core) tombstoned_sources: u64,
    pub(in crate::core) purged_chats: u64,
    pub(in crate::core) committed_batches: u64,
    pub(in crate::core) discovered_bytes: u64,
    pub(in crate::core) processed_bytes: u64,
    pub(in crate::core) full: bool,
    pub(in crate::core) embeddings: u64,
    pub(in crate::core) model_inferences: u64,
    pub(in crate::core) reused_embeddings: u64,
    /// How many of `model_inferences` the remote worker computed; the local
    /// model computed the rest.
    pub(in crate::core) remote_inferences: u64,
    pub(in crate::core) realized_mode: SearchMode,
    /// Why semantic search is not current after this pass: embedding failed, so
    /// the affected messages are searchable by word only until a later pass.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(in crate::core) embedding_error: Option<String>,
    /// With `[embeddings] accelerated`: the engine that embedded this pass, and
    /// why it was the CPU when the GPU could not be used.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(in crate::core) embedding_engine: Option<&'static str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(in crate::core) embedding_fallback: Option<String>,
    pub(in crate::core) model_load_milliseconds: u64,
    pub(in crate::core) storage_setup_milliseconds: u64,
    pub(in crate::core) ingestion_milliseconds: u64,
    pub(in crate::core) search_refresh_milliseconds: u64,
    pub(in crate::core) embedding_milliseconds: u64,
    /// Time spent waiting on the remote worker, including its start.
    pub(in crate::core) remote_milliseconds: u64,
    pub(in crate::core) total_milliseconds: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(in crate::core) shared: Option<shared::Publication>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(in crate::core) backfill: Option<BackfillSummary>,
}

/// What a `--backfill` publication produced.
#[derive(Debug, Clone, serde::Serialize)]
pub struct BackfillSummary {
    pub(crate) id: String,
    pub(crate) revision: i64,
}

impl Response {
    /// Whether the command completed but found a problem, so it exits 1: an
    /// installation report where an expected agent needs attention, an `init`
    /// that left a stale agent registration in place, a `doctor` that found a
    /// problem, or an `uninstall` with a failed step.
    pub fn reports_problem(&self) -> bool {
        match self {
            Self::Installation(report) => report.agents_need_attention(),
            Self::Doctor(report) => !report.healthy(),
            Self::Init(result) => result.left_stale_registration(),
            Self::Uninstall(result) => result.incomplete(),
            _ => false,
        }
    }

    /// The error a partly completed operation ended with: `init` keeps its
    /// setup report when its first index fails, and still exits with this.
    pub fn failure(&self) -> Option<&crate::AppError> {
        match self {
            Self::Init(result) => result.index_error.as_ref(),
            _ => None,
        }
    }

    pub fn needs_retry(&self) -> bool {
        match self {
            Self::Index(result) => result.needs_retry(),
            Self::Init(result) => result
                .index
                .as_ref()
                .is_some_and(|index| index.needs_retry()),
            _ => false,
        }
    }
}

impl IndexResponse {
    /// A retry can help only incomplete silver (a rejected or unfinished
    /// source), messages left without embeddings, or a pending publication.
    /// Records skipped from a source whose rest was applied are permanent
    /// damage, reported but never retried.
    pub(in crate::core) fn needs_retry(&self) -> bool {
        !self.silver.is_complete()
            || self.embedding_error.is_some()
            || self
                .shared
                .as_ref()
                .is_some_and(shared::Publication::is_pending)
    }
}

pub use crate::views::diagnostics::{SearchMode, SearchResponse};

#[derive(Debug, Deserialize, Serialize, schemars::JsonSchema)]
pub struct ViewResponse {
    pub(crate) id: String,
    /// The viewed message's chat and how many of its messages lie outside
    /// the returned window. Local views only.
    #[serde(default, flatten, skip_serializing_if = "Option::is_none")]
    pub chat: Option<crate::storage::ChatWindow>,
    /// How to read on when messages before or after the window were omitted.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) notice: Option<String>,
    pub messages: Vec<crate::storage::Message>,
}

impl ViewResponse {
    /// A page or window without its place in the chat.
    pub(crate) fn messages(id: String, messages: Vec<crate::storage::Message>) -> Self {
        Self {
            id,
            chat: None,
            notice: None,
            messages,
        }
    }

    /// A local view with its place in the chat, and a notice when the chat
    /// continues beyond the returned messages.
    pub(crate) fn window(
        id: String,
        chat: Option<crate::storage::ChatWindow>,
        messages: Vec<crate::storage::Message>,
    ) -> Self {
        let notice = chat.as_ref().and_then(|chat| {
            let omitted = chat.omitted_before + chat.omitted_after;
            (omitted > 0).then(|| {
                let sides = [(chat.omitted_before, "earlier"), (chat.omitted_after, "later")]
                    .into_iter()
                    .filter(|(count, _)| *count > 0)
                    .map(|(count, side)| format!("{count} {side}"))
                    .collect::<Vec<_>>()
                    .join(" and ");
                let noun = if omitted == 1 {
                    "message is"
                } else {
                    "messages are"
                };
                format!(
                    "Showing {} of this chat's {} messages; {sides} {noun} not shown. Raise context (CLI `--context N`) to read more, or view the first or last returned message.",
                    messages.len(),
                    chat.message_count
                )
            })
        });
        Self {
            id,
            chat,
            notice,
            messages,
        }
    }
}

#[derive(Debug, Serialize, schemars::JsonSchema)]
pub struct StatusResponse {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(in crate::core) local_views_error: Option<String>,
    pub(in crate::core) installation: crate::core::installation::Summary,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(in crate::core) coverage: Option<crate::core::coverage::Report>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(in crate::core) shared_error: Option<String>,
    pub(in crate::core) local_artifacts: LocalArtifacts,
    pub(in crate::core) lexical: Option<crate::views::lexical_manifest::Manifest>,
    pub(in crate::core) views: Option<crate::views::manifest::Manifest>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(in crate::core) silver: Option<crate::silver::certificate::Certificate>,
    pub(in crate::core) ready: bool,
    /// Whether the configured local Qdrant answers, apart from schema
    /// compatibility (`local_views_error`) and search readiness (`ready`).
    pub(in crate::core) local_qdrant: crate::views::qdrant::ServiceStatus,
    /// The watcher service installed for this user, when there is one.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(in crate::core) watcher: Option<crate::watch::Service>,
    pub(in crate::core) database_path: Option<PathBuf>,
    pub(in crate::core) chats: u64,
    pub(in crate::core) messages: u64,
    pub(in crate::core) searchable_messages: u64,
    pub(in crate::core) embeddings: u64,
    pub(in crate::core) stored_embeddings: u64,
    pub(in crate::core) models_installed: bool,
    pub(in crate::core) query_models: ModelAvailability,
    pub(in crate::core) semantic_support: bool,
    pub(in crate::core) realized_mode: SearchMode,
    pub(in crate::core) recommended_action: Option<crate::Action>,
    pub(in crate::core) configuration: ConfigurationStatus,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(in crate::core) shared: Option<shared::Publication>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(in crate::core) shared_index: Option<shared::Freshness>,
    /// Duplicate-history report, only when `--shared` asked for it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(in crate::core) duplicates: Option<shared::FingerprintReport>,
}

#[derive(Debug, Serialize, schemars::JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub(in crate::core) enum ModelAvailability {
    NotRequired,
    Available,
    Unavailable,
}

#[derive(Debug, Serialize)]
pub struct ForgetResponse {
    pub(in crate::core) id: String,
    pub(in crate::core) forgotten: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(in crate::core) local_views_error: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(in crate::core) shared: Option<shared::Publication>,
}

#[derive(Debug, Serialize)]
pub struct ModelsInstallResponse {
    pub(in crate::core) installed: bool,
    pub(in crate::core) model_directory: PathBuf,
    #[serde(flatten)]
    pub(in crate::core) summary: semantic::InstallSummary,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(in crate::core) recommended_action: Option<crate::Action>,
    pub(in crate::core) next: &'static str,
}
