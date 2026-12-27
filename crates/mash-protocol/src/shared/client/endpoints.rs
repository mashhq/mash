use super::{Admission, Duration, Semaphore};
#[derive(Clone, Copy)]
pub enum Endpoint {
    Freshness,
    Coverage,
    Search,
    SearchTyping,
    Fingerprints,
    Chats,
    Records,
    Record,
    RecordMutate,
    RecordCapture,
    RecordMatches,
    RecordExtraction,
    RecordExtract,
    RecordRecall,
    RecordQueue,
    RecordReview,
    RecordMove,
    Projects,
    ProjectObserve,
    ProjectChange,
    Catalog,
    ChatPage,
    Chapters,
    GraphNeighbourhood,
    GraphFind,
    Assistant,
    AssistantAsk,
    AssistantAskWithTools,
    References,
    View,
    Contexts,
    Attachments,
    Attachment,
    Query,
    AnalyticsSource,
    AnalyticsRevision,
    AnalyticsCatalog,
    AnalyticsSchema,
    AnalyticsQuery,
    AnalyticsInterpret,
    AnalyticsRuntime,
    AnalyticsBuilderCatalog,
    AnalyticsBuilderInspect,
    AnalyticsBuilderQuery,
    Events,
    Ingestion,
    IngestionBatch,
    Forget,
    UsageClear,
    UsageFence,
    UsageObservations,
    UsageQuestion,
    UsageQuestionFeedback,
    Archive,
    ArchiveImport,
    ReportWriting,
}

impl Endpoint {
    pub(super) const fn bulk(self) -> bool {
        matches!(
            self,
            Self::Ingestion | Self::IngestionBatch | Self::Archive | Self::ArchiveImport
        )
    }

    pub(super) const fn usage_delivery(self) -> bool {
        matches!(self, Self::UsageFence | Self::UsageObservations)
    }

    pub(super) fn capacity(self, admission: &'static Admission) -> &'static Semaphore {
        if self.usage_delivery() {
            &admission.usage
        } else if self.bulk() {
            &admission.bulk
        } else {
            &admission.interactive
        }
    }
    pub(super) const fn route(self) -> &'static str {
        match self {
            Self::Freshness => "freshness",
            Self::Coverage => "coverage",
            Self::Search => "search",
            Self::SearchTyping => "search/typing",
            Self::Fingerprints => "fingerprints",
            Self::Chats => "chats",
            Self::Records => "records",
            Self::Record => "record",
            Self::RecordMutate => "records/mutate",
            Self::RecordCapture => "records/capture",
            Self::RecordMatches => "records/matches",
            Self::RecordExtraction => "records/extraction",
            Self::RecordExtract => "records/extract",
            Self::RecordRecall => "records/recall",
            Self::RecordQueue => "records/queue",
            Self::RecordReview => "records/review",
            Self::RecordMove => "records/move",
            Self::Projects => "projects",
            Self::ProjectObserve => "projects/observe",
            Self::ProjectChange => "projects/change",
            Self::Catalog => "catalog",
            Self::ChatPage => "chat",
            Self::Chapters => "chapters",
            Self::GraphNeighbourhood => "graph/neighbourhood",
            Self::GraphFind => "graph/find",
            Self::Assistant => "assistant",
            Self::AssistantAsk => "assistant/ask",
            Self::AssistantAskWithTools => "assistant/ask-with-tools",
            Self::References => "references",
            Self::View => "view",
            Self::Contexts => "contexts",
            Self::Attachments => "attachments",
            Self::Attachment => "attachment",
            Self::Query => "query",
            Self::AnalyticsSource => "analytics/source",
            Self::AnalyticsRevision => "analytics/revision",
            Self::AnalyticsCatalog => "analytics/catalog",
            Self::AnalyticsSchema => "analytics/schema",
            Self::AnalyticsQuery => "analytics/query",
            Self::AnalyticsInterpret => "analytics/interpret",
            Self::AnalyticsRuntime => "analytics/runtime",
            Self::AnalyticsBuilderCatalog => "analytics/builder/catalog",
            Self::AnalyticsBuilderInspect => "analytics/builder/inspect",
            Self::AnalyticsBuilderQuery => "analytics/builder/query",
            Self::Events => "events",
            Self::Ingestion => "ingestion",
            Self::IngestionBatch => "ingestion/batch",
            Self::Forget => "forget",
            Self::UsageClear => "usage/clear",
            Self::UsageFence => "usage/fence",
            Self::UsageObservations => "usage/observations",
            Self::UsageQuestion => "usage/question",
            Self::UsageQuestionFeedback => "usage/question/feedback",
            Self::Archive => "archive",
            Self::ArchiveImport => "archive/import",
            Self::ReportWriting => "analytics/report-writing",
        }
    }

    pub(in crate::shared) const fn timeout(self) -> Duration {
        if self.bulk() {
            super::super::BULK_TIMEOUT
        } else if matches!(self, Self::Events) {
            // A stream stays open; its reader reconnects after this long.
            Duration::from_secs(3600)
        } else if matches!(self, Self::AssistantAsk | Self::AssistantAskWithTools) {
            super::super::protocol::assistant::ANSWER_DEADLINE
                .saturating_add(Duration::from_secs(15))
        } else if matches!(self, Self::Attachment) {
            Duration::from_secs(15)
        } else if self.usage_delivery() {
            Duration::from_secs(5)
        } else if matches!(self, Self::Fingerprints | Self::Catalog) {
            // These enumerate the fleet. Catalogs include provider titles,
            // which may be full opening prompts rather than short labels.
            Duration::from_secs(10)
        } else if matches!(
            self,
            Self::AnalyticsSource
                | Self::AnalyticsCatalog
                | Self::AnalyticsQuery
                | Self::AnalyticsBuilderQuery
        ) {
            Duration::from_secs(125)
        } else if matches!(self, Self::AnalyticsInterpret) {
            // The canonical selection and final revision fence surround one model call.
            Duration::from_secs(150)
        } else if matches!(self, Self::AnalyticsRuntime | Self::ReportWriting) {
            // The longest analysis the runtime accepts, and room to answer.
            Duration::from_secs(185)
        } else if matches!(
            self,
            Self::AnalyticsRevision
                | Self::Assistant
                | Self::AnalyticsSchema
                | Self::AnalyticsBuilderCatalog
                | Self::AnalyticsBuilderInspect
        ) {
            Duration::from_secs(10)
        } else if matches!(
            self,
            Self::Query
                | Self::Coverage
                | Self::RecordMutate
                | Self::RecordReview
                | Self::GraphNeighbourhood
                | Self::GraphFind
                | Self::RecordExtract
                | Self::ProjectChange
                | Self::RecordMove
                | Self::Forget
                | Self::UsageClear
                | Self::UsageQuestion
                | Self::UsageQuestionFeedback
        ) {
            // The server runs a bounded query; leave room for its 30s budget.
            Duration::from_secs(35)
        } else if matches!(self, Self::Search | Self::SearchTyping | Self::Freshness) {
            // Exact vector retrieval over a full node can take nearly two
            // seconds before network transit and typed response decoding.
            // Freshness counts each node's canonical history through its indexes.
            Duration::from_secs(5)
        } else {
            Duration::from_secs(2)
        }
    }
}
