//! Typed responses and their completion state.
use super::{ConfigurationStatus, Deserialize, PathBuf, Response, Serialize, semantic, shared};
#[derive(Debug, Serialize)]
pub struct IndexResponse {
    #[serde(flatten)]
    pub(in crate::core) summary: mash_protocol::delivery::scan::Summary,
    pub(in crate::core) total_milliseconds: u64,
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
    pub(in crate::core) fn needs_retry(&self) -> bool {
        self.summary.incomplete_scans > 0
    }

    /// What the pass scanned and delivered.
    pub fn into_summary(self) -> mash_protocol::delivery::scan::Summary {
        self.summary
    }
}

pub use crate::views::diagnostics::{SearchMode, SearchResponse};

#[derive(Debug, Deserialize, Serialize, schemars::JsonSchema)]
pub struct ViewResponse {
    pub(crate) id: String,
    /// The viewed message's chat and how many of its messages lie outside
    /// the returned window.
    #[serde(default, flatten, skip_serializing_if = "Option::is_none")]
    pub chat: Option<crate::storage::ChatWindow>,
    /// How to read on when messages before or after the window were omitted.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) notice: Option<String>,
    pub messages: Vec<crate::storage::Message>,
    /// The places the chat moved on, each with its first message and
    /// ordinals, when it has any. Only `view` reads them.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub chapters: Option<crate::shared::protocol::chapters::ChatChapters>,
}

impl ViewResponse {
    /// A view with its place in the chat, and a notice when the chat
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
            chapters: None,
        }
    }
}

#[derive(Debug, Serialize, schemars::JsonSchema)]
pub struct StatusResponse {
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub(in crate::core) connectors: Vec<crate::core::inspection::connectors::ConnectorStatus>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub(in crate::core) exporters: Vec<mash_ingest::interchange::Report>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(in crate::core) exporter_error: Option<String>,
    pub(in crate::core) installation: crate::core::installation::Summary,
    pub(in crate::core) ready: bool,
    pub(in crate::core) server: Option<crate::config::ServerConnection>,
    pub(in crate::core) history: Option<shared::Freshness>,
    pub(in crate::core) uploads: Option<mash_protocol::delivery::Status>,
    pub(in crate::core) upload_error: Option<String>,
    pub(in crate::core) coverage: Option<crate::core::coverage::Report>,
    pub(in crate::core) watcher: Option<crate::watch::Service>,
    pub(in crate::core) configuration: ConfigurationStatus,
    /// Machines whose history an upgrade asks to be read again.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub(in crate::core) rereads: Vec<crate::core::inspection::Reread>,
    /// Saved memory for the project status was asked from, and how much of
    /// the session-start index's budget it uses.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(in crate::core) memory: Option<crate::core::inspection::ProjectMemory>,
    /// Why memory could not be read from a service that answered.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(in crate::core) memory_error: Option<String>,
    /// Where the service's background annotation stands, when it is on.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(in crate::core) background_annotation:
        Option<crate::core::inspection::BackgroundAnnotation>,
}

pub type ForgetResponse = shared::protocol::ForgetResult;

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
