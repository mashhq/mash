//! Analytical tools share the application's typed source and execution boundary.
use super::{Mash, Operation, core};
use rmcp::schemars;
use rmcp::{
    handler::server::wrapper::Parameters,
    model::{CallToolResult, ContentBlock},
    tool, tool_router,
};
use serde::Deserialize;

mod annotate;
mod graph;
mod project_tools;
mod stored_topics;

#[derive(Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub(super) struct QueryHistory {
    /// Declarative query over one machine's canonical history.
    pub(super) request: Option<crate::history_query::Request>,
    /// PostgreSQL SELECT over the documented Insights views.
    pub(super) sql: Option<String>,
    /// Authorized machine. Typed requests default to this machine, SQL to all machines.
    #[serde(default)]
    pub(super) node: Option<String>,
    /// Maximum rows in sql mode; request carries its own limit.
    pub(super) limit: Option<u32>,
}

#[derive(Deserialize, serde::Serialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub(super) struct View {
    /// Copy lookup.view from a search hit or `list_chats` row; id is a message ID, or a chat ID, which opens the chat at its first message.
    pub(super) id: String,
    /// Number of adjacent messages on each side (default 0); message bodies are never truncated.
    pub(super) context: Option<u32>,
    /// Machine ID copied from the result's lookup.view.
    pub(super) shared: Option<String>,
}

impl Mash {
    /// Direct tools for querying and analysing history.
    pub(super) fn analytics_tools() -> rmcp::handler::server::router::tool::ToolRouter<Self> {
        Self::analytics_router() + Self::graph_router() + Self::project_router()
    }
}

#[tool_router(router = analytics_router, vis = "pub(super)")]
impl Mash {
    #[tool(
        annotations(read_only_hint = true, destructive_hint = false),
        description = "Recover where work stopped in a project or a specific chat. Returns recent dialogue, explicit Mash handoffs and recorded choices or outcomes with openable message citations. The last 14 days are the default for a project. Use before_ms to replay from a past cutoff. Never indexes or calls a model. Historical claims need a fresh check before reporting live status."
    )]
    async fn resume_context(
        &self,
        Parameters(input): Parameters<core::history_evidence::Resume>,
    ) -> CallToolResult {
        self.execute(Operation::HistoryEvidence(
            core::history_evidence::Request::Resume(input),
        ))
        .await
    }

    #[tool(
        annotations(read_only_hint = true, destructive_hint = false),
        description = "Find observed tool failures in one archived chat. Returns the earliest matching failures, the calling and result messages, and nearby dialogue. Use tool to filter by a recorded tool or program name and before_ms for a historical cutoff. No model or live diagnosis is run. Missing outcomes do not establish success, and a later successful call does not prove a fix."
    )]
    async fn explain_failure(
        &self,
        Parameters(input): Parameters<core::history_evidence::Failure>,
    ) -> CallToolResult {
        self.execute(Operation::HistoryEvidence(
            core::history_evidence::Request::Failure(input),
        ))
        .await
    }

    #[tool(
        annotations(read_only_hint = true, destructive_hint = false),
        description = "Find decisions in one chat or project and read the evidence behind them. Returns saved decisions with their recorded rationale, review and state, and recorded choices with quotes and message citations. Use subject for a literal phrase and before_ms to exclude evidence recorded at or after a cutoff. A recorded choice can be an observation; consult its citation before attributing approval. The default project window is 30 days."
    )]
    async fn decision_history(
        &self,
        Parameters(input): Parameters<core::history_evidence::DecisionHistory>,
    ) -> CallToolResult {
        self.execute(Operation::HistoryEvidence(
            core::history_evidence::Request::Decisions(input),
        ))
        .await
    }

    #[tool(
        annotations(read_only_hint = true, destructive_hint = false),
        description = "Trace what Mash observed after a cited message. Give its lookup.view as anchor. Returns cited file, commit, issue and PR references, with made, edited, read and mentioned distinguished. By default stays in the anchor's chat. To follow one artifact across chats give project and artifact; that search defaults to the next 30 days. Sequence alone does not establish cause or current repository state."
    )]
    async fn trace_change(
        &self,
        Parameters(input): Parameters<core::history_evidence::Trace>,
    ) -> CallToolResult {
        self.execute(Operation::HistoryEvidence(
            core::history_evidence::Request::Trace(input),
        ))
        .await
    }

    #[tool(
        annotations(read_only_hint = true, destructive_hint = false),
        description = "Count or list canonical history with a typed request targeting messages, chats or turns, or run PostgreSQL SELECT over the documented Insights views. Filters include agent, chat, role and time. Give exactly one of request or sql. Use node to select one authorized machine."
    )]
    async fn query_history(&self, Parameters(input): Parameters<QueryHistory>) -> CallToolResult {
        match (input.request, input.sql) {
            (Some(request), None) => {
                self.execute(Operation::Query {
                    request,
                    node: input.node,
                })
                .await
            }
            (None, Some(sql)) => {
                self.execute(Operation::Analytics(core::insights::Request::Query(
                    Box::new(core::insights::Query {
                        nodes: input.node.map(|node| vec![node]),
                        selection: None,
                        sql,
                        parameters: std::collections::BTreeMap::default(),
                        limits: core::insights::Limits {
                            max_rows: input.limit.unwrap_or(200),
                            ..Default::default()
                        },
                        chart: None,
                    }),
                )))
                .await
            }
            _ => CallToolResult::error(vec![ContentBlock::text(
                "provide exactly one of request or sql",
            )]),
        }
    }

    #[tool(
        annotations(read_only_hint = true, destructive_hint = false),
        description = "Describe Mash Insights analytical views and their columns. Use these documented views for read-only analytical SQL over canonical history."
    )]
    async fn describe_analytics(&self) -> CallToolResult {
        self.execute(Operation::Analytics(core::insights::Request::Schema))
            .await
    }

    #[tool(
        annotations(read_only_hint = true, destructive_hint = false),
        description = "Run parameterized read-only analytical SQL against Mash Insights views. Returns bounded rows, source provenance and, when chart is given, visualization: a renderer-neutral hint naming the columns to draw, for the host to draw with its own tools. Inspect describe_analytics first; source coverage, truncation and provenance.coverage (how many selected chats have the derived sessions, spans, programs or references a query read) must qualify conclusions."
    )]
    async fn query_analytics(
        &self,
        Parameters(input): Parameters<core::insights::Query>,
    ) -> CallToolResult {
        self.execute(Operation::Analytics(core::insights::Request::Query(
            Box::new(input),
        )))
        .await
    }

    #[tool(
        annotations(read_only_hint = true, destructive_hint = false),
        description = "Discover the structured analytics builder's measures, fields, row grains, units, missing-data behavior and supported aggregations. Start here for questions about prompting, model usage, response length, turn or session duration and tool runtimes. Use query_analytics_builder to execute and inspect_analytics_query to inspect generated SQL."
    )]
    async fn describe_analytics_builder(&self) -> CallToolResult {
        self.execute(Operation::Analytics(
            core::insights::Request::BuilderCatalog,
        ))
        .await
    }

    #[tool(
        annotations(read_only_hint = true, destructive_hint = false),
        description = "Validate and compile a version 1 structured analytical request. Returns generated SQL, bound values, resolved measure definitions and static performance advice. Compilation reads no history. Use the same request in query_analytics_builder for measured results."
    )]
    async fn inspect_analytics_query(
        &self,
        Parameters(input): Parameters<mash_app::analytics::builder::Request>,
    ) -> CallToolResult {
        self.execute(Operation::Analytics(
            core::insights::Request::BuilderInspect(Box::new(input)),
        ))
        .await
    }

    #[tool(
        annotations(read_only_hint = true, destructive_hint = false),
        description = "Run a structured analytical request through Mash's SQL compiler. Discover measures, fields and executable examples with describe_analytics_builder. For prompting by agent and machine, choose version 1, measure prompts and group_by agent and machine. Put these fields in request and optionally supply chart. Selection uses inclusive start/exclusive end epoch milliseconds. Compatible measures share one row grain. Returns chart-ready rows, source coverage, generated SQL, static advice and measured service timings. Qualify findings with missing-data warnings and truncation."
    )]
    async fn query_analytics_builder(
        &self,
        Parameters(input): Parameters<core::insights::builder::Query>,
    ) -> CallToolResult {
        self.execute(Operation::Analytics(core::insights::Request::BuilderQuery(
            Box::new(input),
        )))
        .await
    }

    #[tool(
        annotations(read_only_hint = true, destructive_hint = false),
        description = "Read the service-owned dialogue topic hierarchy with request.action=stored_topics and request.selection (inclusive start/exclusive end UTC epoch milliseconds, machines, projects, agents, chats or turns). Returns stable topic IDs, parents, scoped keyword labels and centroids, real member references, measured coverage and current/stale/missing state. Reading never fits another model, downloads or spends. Missing local embeddings include the install instruction; an existing stale hierarchy stays readable. Legacy NMF/LDA/BERTopic and ad-hoc cluster fitting are retired without reinterpreting their defaults; saved historical results keep their methods and labels. Explicit supplied categories remain named analyses. For a reflection use the legacy request.action=reflection with RFC3339 selection.start/end and time_zone: agents read facts and the saved writeup, while Mash writes reflections in the dashboard."
    )]
    async fn analyze_history(
        &self,
        Parameters(input): Parameters<stored_topics::Analyze>,
    ) -> CallToolResult {
        self.execute(Operation::Analytics(input.into_request()))
            .await
    }
}
