//! Stable typed requests and responses shared by CLI and MCP.
use crate::config::ConfigurationStatus;
use crate::provider::Provider;
use crate::{semantic, shared};
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

#[derive(Debug, Clone, Default)]
pub struct Paths {
    pub config: Option<PathBuf>,
    pub models_dir: Option<PathBuf>,
}

impl Paths {
    pub fn configuration(&self) -> Result<PathBuf, crate::AppError> {
        self.config
            .clone()
            .map_or_else(crate::config::default_path, Ok)
    }
}

#[derive(Debug, Clone)]
pub struct Request {
    pub paths: Paths,
    pub operation: Operation,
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
    pub full: bool,
    pub provider: Vec<Provider>,
    pub since_days: Option<u32>,
    pub all_history: bool,
    pub reading: Reading,
}

#[derive(Debug, Clone)]
pub enum Operation {
    RecordMutation(crate::records::Mutation),
    /// The person's decision about a record, from the dashboard.
    RecordReview(crate::records::review::Request),
    Records(crate::records::List),
    Record(crate::records::Get),
    RecallRecords(crate::records::recall::Request),
    /// The records that need the person, with why.
    RecordQueue(crate::records::queue::Request),
    RecordCapture(crate::records::capture::Request),
    RecordMatches(crate::records::matches::Request),
    ExtractionCheckpoint(crate::records::extraction::Inspect),
    ExtractRecords(crate::records::extraction::Request),
    /// The group's projects and what to ask the person about them.
    Projects(crate::projects::List),
    /// One of the person's decisions about a project.
    ProjectChange(crate::projects::Change),
    /// Move records to another scope, or preview that.
    RecordMove(crate::records::moving::Request),
    /// Configure, register with agents and index for the first time.
    Init(super::setup::InitRequest),
    Index(IndexRequest),
    DashboardCatalog,
    /// Dashboard node identities resolve locally without first listing chats.
    ChatContext {
        id: String,
        context: u32,
        node: Option<String>,
    },
    ListChats {
        input: Box<crate::chat_catalog::Request>,
        diagnostics: bool,
    },
    Search {
        query: String,
        intent: Option<crate::views::exact::Intent>,
        limit: Option<usize>,
        offset: usize,
        unit: Option<crate::search_results::SearchUnit>,
        fusion: crate::views::config::FusionOverrides,
        ranking: Option<crate::views::config::Ranking>,
        vector_search: Option<crate::views::vector::Search>,
        diagnostics: bool,
        filters: Box<crate::search_filter::Selection>,
    },
    /// Search the selected history while the reader types, by words,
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
        node: Option<String>,
    },
    /// One machine's chat messages by display position.
    ChatMessages {
        chat_id: String,
        offset: u32,
        limit: u32,
        node: Option<String>,
    },
    /// One machine's chat's chapters: the places it moved on.
    Chapters {
        chat_id: String,
        node: Option<String>,
    },
    /// Keep the summary and chapter names Mashy wrote for a chat.
    KeepChapterNames(crate::shared::protocol::chapters::ChapterNames),
    /// Annotation through the service: estimate, run, progress, a chat's.
    Annotations(super::annotations::Request),
    /// The graph explorer's reads: a node's links, or nodes by label.
    Graph(super::graph::Request),
    Status {
        coverage: Option<super::coverage::Scope>,
        /// The directory whose project's memory is reported; none reads no
        /// memory.
        project: Option<std::path::PathBuf>,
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
    Analytics(super::insights::Request),
    /// A question answered by a plan the calling agent wrote; the agent
    /// reads what the steps found.
    Questions(Box<super::questions::actions::Action>),
    /// A declarative history query, scoped to one authorized machine.
    Query {
        request: crate::silver_query::Request,
        node: Option<String>,
    },
    ModelsInstall,
    /// Set up, upgrade and start the Mash service on this computer, with
    /// the runtime it was set up with unless one is named.
    ServiceStart {
        runtime: super::stack::Choice,
    },
    /// Install the Mash Insights runtime into that service, or repair or
    /// upgrade it.
    InsightsInstall,
    /// Remove that runtime; saved reports stay.
    InsightsUninstall,
    /// Stop that service; data and settings stay.
    ServiceStop,
    /// Remove what Mash created on this machine, or report that plan.
    Uninstall(super::uninstall::Request),
    ExportSilver {
        directory: PathBuf,
    },
    ImportSilver {
        directory: PathBuf,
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

impl Operation {
    /// Status as a person or agent asks for it, with the memory of the
    /// project the process runs in.
    pub fn status(coverage: Option<super::coverage::Scope>) -> Self {
        Self::Status {
            coverage,
            project: std::env::current_dir().ok(),
        }
    }
}

/// One attachment of a message the dashboard shows, read from where
/// `ChatMessages` with the same `node` and `shared` reads that message.
#[derive(Debug, Clone)]
pub struct ChatAttachment {
    pub message_id: String,
    pub attachment_id: String,
    pub node: Option<String>,
}

#[derive(Debug, Serialize)]
#[serde(untagged)]
pub enum Response {
    RecordMutation(crate::records::Receipt),
    Records(crate::records::Page),
    Record(crate::records::Record),
    RecallRecords(crate::records::recall::Response),
    RecordQueue(crate::records::queue::Response),
    RecordCapture(crate::records::capture::Response),
    RecordMatches(crate::records::matches::Response),
    ExtractionCheckpoint(crate::records::extraction::State),
    ExtractRecords(crate::records::extraction::Result),
    Projects(crate::projects::Listing),
    ProjectChanged(crate::projects::Changed),
    RecordMoved(crate::records::moving::Response),
    Init(super::setup::InitResponse),
    Index(IndexResponse),
    ListChats(super::chats::Response),
    DashboardCatalog(super::chats::DashboardCatalog),
    Search(SearchResponse),
    View(ViewResponse),
    Chapters(crate::shared::protocol::chapters::ChatChapters),
    Questions(Box<super::questions::actions::Outcome>),
    Annotations(super::annotations::Response),
    Graph(super::graph::Response),
    Status(Box<StatusResponse>),
    Installation(super::installation::Report),
    Doctor(super::doctor::Response),
    Forget(ForgetResponse),
    Query(serde_json::Value),
    Analytics(super::insights::Response),
    ModelsInstall(ModelsInstallResponse),
    ServiceStart(super::stack::StartResponse),
    ServiceStop(super::stack::StopResponse),
    Insights(super::stack::insights::Response),
    Uninstall(super::uninstall::Response),
    ExportSilver(super::archive::Exported),
    ImportSilver(super::archive::Imported),
    ListAttachments(crate::attachments::Listing),
    GetAttachment(crate::attachments::Retrieved),
}

mod responses;
pub use responses::*;
