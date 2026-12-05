//! Stable typed requests and responses shared by CLI and MCP.
use crate::config::ConfigurationStatus;
use crate::provider::Provider;
pub(super) use crate::views::readiness::{Artifacts as LocalArtifacts, State as ArtifactState};
use crate::{semantic, shared};
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

#[derive(Debug, Clone, Default)]
pub struct Paths {
    pub config: Option<PathBuf>,
    pub db: Option<PathBuf>,
    pub models_dir: Option<PathBuf>,
}

#[derive(Debug, Clone)]
pub struct Request {
    pub paths: Paths,
    pub operation: Operation,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum IndexMode {
    #[default]
    ProviderFiles,
    LocalViews,
}

impl IndexMode {
    pub const fn from_rebuild_flag(local_views: bool) -> Self {
        if local_views {
            Self::LocalViews
        } else {
            Self::ProviderFiles
        }
    }
}

/// Which admitted sources an index pass reads.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Reading {
    /// Those that changed since they were last read.
    #[default]
    Changed,
    /// All of them, so a release that reads history differently takes effect
    /// on chats indexed before it.
    Everything,
}

#[derive(Debug, Clone, Default)]
pub struct IndexRequest {
    pub mode: IndexMode,
    pub full: bool,
    pub provider: Vec<Provider>,
    pub since_days: Option<u32>,
    pub all_history: bool,
    pub reading: Reading,
    /// Watch passes queue publication instead of awaiting it, so a slow
    /// network publisher never occupies the local indexing task.
    pub defer_publication: bool,
    /// Publish as a progressive baseline instead of a replacing snapshot.
    pub backfill: Option<String>,
}

#[derive(Debug, Clone)]
pub enum Operation {
    RecordMutation(crate::records::Mutation),
    Records(crate::records::List),
    Record(crate::records::Get),
    RecallRecords(crate::records::recall::Request),
    RecordCapture(crate::records::capture::Request),
    RecordMatches(crate::records::matches::Request),
    ExtractionCheckpoint(crate::records::extraction::Inspect),
    ExtractRecords(crate::records::extraction::Request),
    /// Configure, register with agents and index for the first time.
    Init(super::setup::InitRequest),
    Index(IndexRequest),
    /// `shared_only` leaves out this machine's own index, for a machine that
    /// only serves the shared one.
    DashboardCatalog {
        shared_only: bool,
    },
    /// Dashboard node identities resolve locally without first listing chats.
    ChatContext {
        id: String,
        context: u32,
        node: Option<String>,
    },
    ListChats {
        input: Box<crate::chat_catalog::Request>,
        local: bool,
        shared: bool,
        diagnostics: bool,
    },
    Search {
        shared_vector_search: Option<crate::views::vector::Search>,
        query: String,
        intent: Option<crate::views::exact::Intent>,
        limit: Option<usize>,
        offset: usize,
        unit: Option<crate::search_results::SearchUnit>,
        fusion: crate::views::config::FusionOverrides,
        ranking: Option<crate::views::config::Ranking>,
        diagnostics: bool,
        filters: Box<crate::search_filter::Selection>,
        shared: bool,
        local: bool,
    },
    /// Search while the reader types: this machine's index only, by words,
    /// each also by its prefix and typo alternatives, even for one term.
    /// Pressing Enter runs the full `Search`.
    LiveSearch {
        query: String,
        limit: Option<usize>,
        filters: Box<crate::search_filter::Selection>,
    },
    View {
        id: String,
        context: u32,
        shared: Option<String>,
    },
    /// One local or shared chat's messages by display position, for the dashboard.
    ChatMessages {
        chat_id: String,
        offset: u32,
        limit: u32,
        node: Option<String>,
        shared: bool,
    },
    Status {
        shared: bool,
        coverage: Option<super::coverage::Scope>,
    },
    /// Examine this machine and name what is wrong and how to repair it.
    Doctor,
    Installation {
        agents: Vec<super::installation::Agent>,
        /// The MCP contract fingerprint each configured server must report
        /// when started and asked; `None` starts nothing.
        probe: Option<String>,
    },
    Forget {
        id: String,
    },
    /// One read-only SQL statement over local silver.
    QuerySilver {
        sql: String,
        limit: usize,
        timeout_seconds: u64,
    },
    /// Complete canonical source for the optional Mash Insights engine.
    AnalyticsSource {
        shared: bool,
        selection: Option<crate::analytics::Selection>,
        scope: Option<crate::analytics::SnapshotScope>,
        plan: Option<crate::analytics::ReadPlan>,
    },
    Analytics(super::insights::Request),
    /// A typed, declarative query over the stable views.
    QueryStructured {
        request: crate::silver_query::Request,
        timeout_seconds: u64,
    },
    /// The same request over the configured shared index, scoped by the
    /// bearer token's group; `node` defaults to this node.
    QueryShared {
        request: crate::silver_query::Request,
        node: Option<String>,
    },
    ModelsInstall,
    /// Download, verify and start the pinned local Qdrant service.
    QdrantInstall,
    /// Stop and unregister it; its storage stays unless asked.
    QdrantUninstall {
        delete_storage: bool,
    },
    /// List Mash's views groups in Qdrant that no index uses; remove them on request.
    QdrantPrune(super::qdrant_prune::Request),
    /// Remove what Mash created on this machine, or report that plan.
    Uninstall(super::uninstall::Request),
    ExportSilver {
        directory: PathBuf,
    },
    ImportSilver {
        directory: PathBuf,
        database: PathBuf,
        keep_identity: bool,
    },
    ListAttachments {
        message_id: String,
        shared: Option<String>,
    },
    GetAttachment {
        message_id: String,
        attachment_id: String,
        shared: Option<String>,
    },
    ChatAttachment(ChatAttachment),
}

/// One attachment of a message the dashboard shows, read from where
/// `ChatMessages` with the same `node` and `shared` reads that message.
#[derive(Debug, Clone)]
pub struct ChatAttachment {
    pub message_id: String,
    pub attachment_id: String,
    pub node: Option<String>,
    pub shared: bool,
}

#[derive(Debug, Serialize)]
#[serde(untagged)]
pub enum Response {
    RecordMutation(crate::records::Receipt),
    Records(crate::records::Page),
    Record(crate::records::Record),
    RecallRecords(crate::records::recall::Response),
    RecordCapture(crate::records::capture::Response),
    RecordMatches(crate::records::matches::Response),
    ExtractionCheckpoint(crate::records::extraction::State),
    ExtractRecords(crate::records::extraction::Result),
    Init(super::setup::InitResponse),
    Index(IndexResponse),
    ListChats(super::chats::Response),
    DashboardCatalog(super::chats::DashboardCatalog),
    Search(SearchResponse),
    View(ViewResponse),
    Status(Box<StatusResponse>),
    Installation(super::installation::Report),
    Doctor(super::doctor::Response),
    Forget(ForgetResponse),
    Query(serde_json::Value),
    AnalyticsSource(crate::analytics::Snapshot),
    Analytics(super::insights::Response),
    ModelsInstall(ModelsInstallResponse),
    QdrantInstall(super::qdrant::InstallResponse),
    QdrantUninstall(super::qdrant::UninstallResponse),
    QdrantPrune(super::qdrant_prune::Response),
    Uninstall(super::uninstall::Response),
    ExportSilver(crate::export::Exported),
    ImportSilver(crate::export::Imported),
    ListAttachments(crate::attachments::Listing),
    GetAttachment(crate::attachments::Retrieved),
}

mod responses;
pub use responses::*;
