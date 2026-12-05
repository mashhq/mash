//! Typed responses and their completion state.
use super::{ConfigurationStatus, Deserialize, PathBuf, Response, Serialize, semantic, shared};
#[derive(Debug, Serialize)]
pub struct IndexResponse {
    #[serde(flatten)]
    pub(in crate::core) summary: mash_sync::delivery::scan::Summary,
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
    pub(in crate::core) installation: crate::core::installation::Summary,
    pub(in crate::core) ready: bool,
    pub(in crate::core) server: Option<crate::config::ServerConnection>,
    pub(in crate::core) history: Option<shared::Freshness>,
    pub(in crate::core) uploads: Option<mash_sync::delivery::Status>,
    pub(in crate::core) upload_error: Option<String>,
    pub(in crate::core) coverage: Option<crate::core::coverage::Report>,
    pub(in crate::core) watcher: Option<crate::watch::Service>,
    pub(in crate::core) configuration: ConfigurationStatus,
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
