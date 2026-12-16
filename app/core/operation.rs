//! Facts about each operation that more than one caller needs. Both matches
//! are exhaustive, so a new operation cannot compile until it says how it is
//! logged and whether it changes anything.
use super::models::Operation;

impl Operation {
    /// The name its request is logged under.
    pub fn name(&self) -> &'static str {
        match self {
            Self::RecordMutation(_)
            | Self::RecordReview(_)
            | Self::ExtractRecords(_)
            | Self::RecordMove(_) => "record_mutation",
            Self::Records(_)
            | Self::Record(_)
            | Self::RecallRecords(_)
            | Self::RecordQueue(_)
            | Self::RecordCapture(_)
            | Self::RecordMatches(_)
            | Self::ExtractionCheckpoint(_) => "records",
            Self::Projects(_) => "projects",
            Self::ProjectChange(_) => "project_change",
            Self::Init(_) => "init",
            Self::Index(_) => "index",
            Self::ListChats { .. } | Self::DashboardCatalog { .. } => "list_chats",
            Self::Search { .. } => "search",
            Self::LiveSearch { .. } => "live_search",
            Self::View { .. } | Self::ChatMessages { .. } | Self::ChatContext { .. } => "view",
            Self::Chapters { .. } => "chapters",
            Self::KeepChapterNames(_) => "chapter_names",
            Self::Annotations(_) => "annotations",
            Self::Graph(_) => "graph",
            Self::Questions(_) => "question",
            Self::Status { .. } | Self::Installation { .. } => "status",
            Self::Doctor => "doctor",
            Self::Forget { .. } => "forget",
            Self::Analytics(_) | Self::Query { .. } => "query",
            Self::ModelsInstall => "models_install",
            Self::ServiceStart { .. } => "services_start",
            Self::ServiceStop => "services_stop",
            Self::InsightsInstall => "insights_install",
            Self::InsightsUninstall => "insights_uninstall",
            Self::Uninstall(_) => "uninstall",
            Self::ExportSilver { .. } => "export_silver",
            Self::ImportSilver { .. } => "import_silver",
            Self::ListAttachments { .. } => "list_attachments",
            Self::GetAttachment { .. } | Self::ChatAttachment(_) => "get_attachment",
        }
    }

    /// How long it may run before it fails as timed out. Only searches have
    /// one: every search, including any wait for model capacity, ends by it
    /// rather than hanging, though blocking work already started may finish
    /// unobserved. A search run on each keystroke is worth nothing once the
    /// reader has typed on, so it gives up far sooner.
    pub fn deadline(&self) -> Option<std::time::Duration> {
        match self {
            Self::Search { .. } => Some(std::time::Duration::from_secs(15)),
            Self::LiveSearch { .. } => Some(std::time::Duration::from_secs(5)),
            _ => None,
        }
    }

    /// Whether it changes stored history, records, models, services or files,
    /// so a long-lived server runs it alone and only while it is current.
    /// Reads may run alongside one another.
    pub fn writes(&self) -> bool {
        match self {
            Self::Analytics(super::insights::Request::Report { request, .. }) => request.writes(),
            Self::Analytics(super::insights::Request::Document(request)) => request.writes(),
            // Without a confirm a move only previews.
            Self::RecordMove(request) => request.confirm.is_some(),
            Self::Annotations(request) => request.writes(),
            Self::Questions(action) => action.writes(),
            Self::Analytics(
                super::insights::Request::ReflectionSave(_)
                | super::insights::Request::DocumentSection(_),
            )
            | Self::Index(_)
            | Self::RecordMutation(_)
            | Self::RecordReview(_)
            | Self::ExtractRecords(_)
            | Self::ProjectChange(_)
            | Self::KeepChapterNames(_)
            | Self::Forget { .. }
            | Self::ModelsInstall
            | Self::ServiceStart { .. }
            | Self::ServiceStop
            | Self::InsightsInstall
            | Self::InsightsUninstall
            | Self::ExportSilver { .. }
            | Self::ImportSilver { .. }
            | Self::Init(_)
            | Self::Uninstall(_) => true,
            Self::Records(_)
            | Self::Record(_)
            | Self::RecallRecords(_)
            | Self::RecordQueue(_)
            | Self::RecordCapture(_)
            | Self::RecordMatches(_)
            | Self::ExtractionCheckpoint(_)
            | Self::Projects(_)
            | Self::ListChats { .. }
            | Self::DashboardCatalog { .. }
            | Self::ChatContext { .. }
            | Self::Search { .. }
            | Self::LiveSearch { .. }
            | Self::View { .. }
            | Self::ChatMessages { .. }
            | Self::Chapters { .. }
            | Self::Status { .. }
            | Self::Doctor
            | Self::Installation { .. }
            | Self::Analytics(_)
            | Self::Graph(_)
            | Self::Query { .. }
            | Self::ListAttachments { .. }
            | Self::GetAttachment { .. }
            | Self::ChatAttachment(_) => false,
        }
    }
}
