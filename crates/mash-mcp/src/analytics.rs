//! Analytical tools share the application's typed source and execution boundary.
use super::{Mash, Operation, core};
use rmcp::schemars;
use rmcp::{
    handler::server::wrapper::Parameters,
    model::{CallToolResult, ContentBlock},
    tool, tool_router,
};
use serde::Deserialize;

#[derive(Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub(super) struct QuerySilver {
    /// Declarative query over one machine's canonical history.
    pub(super) request: Option<crate::silver_query::Request>,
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
    /// Copy lookup.view from a search hit or `list_chats` row; id is a message ID, not a chat ID.
    pub(super) id: String,
    /// Number of adjacent messages on each side (default 0); message bodies are never truncated.
    pub(super) context: Option<u32>,
    /// Machine ID copied from the result's lookup.view.
    pub(super) shared: Option<String>,
}

#[tool_router(router = analytics_router, vis = "pub(super)")]
impl Mash {
    #[tool(
        annotations(read_only_hint = true, destructive_hint = false),
        description = "Count or list canonical history with a typed request targeting messages, chats or turns, or run PostgreSQL SELECT over the documented Insights views. Filters include agent, chat, role and time. Give exactly one of request or sql. Use node to select one authorized machine."
    )]
    async fn query_silver(&self, Parameters(input): Parameters<QuerySilver>) -> CallToolResult {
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
                    core::insights::Query {
                        nodes: input.node.map(|node| vec![node]),
                        selection: None,
                        sql,
                        parameters: std::collections::BTreeMap::default(),
                        limits: core::insights::Limits {
                            max_rows: input.limit.unwrap_or(200),
                            ..Default::default()
                        },
                        chart: None,
                    },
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
        description = "Describe Mash Insights analytical views and their columns. Use these documented views for read-only analytical SQL over canonical silver history."
    )]
    async fn describe_analytics(&self) -> CallToolResult {
        self.execute(Operation::Analytics(core::insights::Request::Schema))
            .await
    }

    #[tool(
        annotations(read_only_hint = true, destructive_hint = false),
        description = "Run parameterized read-only analytical SQL against Mash Insights views. Returns bounded rows, source provenance and optional chart specification. Inspect describe_analytics first; source coverage and truncation must qualify conclusions."
    )]
    async fn query_analytics(
        &self,
        Parameters(input): Parameters<core::insights::Query>,
    ) -> CallToolResult {
        self.execute(Operation::Analytics(core::insights::Request::Query(input)))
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
        description = "Discover themes or cluster related chats and turns from canonical dialogue, or reflect on a period. For a reflection, set action reflection with selection.start, selection.end (RFC 3339) and time_zone: it returns measured facts, a bounded dialogue sample and the saved writeup with its state (none, current or stale). To keep a writeup, cite exact quotes from that period's messages and pass it to save_reflection. Preview the selected scope first. Choose NMF or LDA for overlapping word-based themes, or BERTopic for semantic topic assignments. BERTopic topic_count accepts auto for density-based discovery with unclassified units or an integer for fixed-count grouping. BERTopic, clusters, focus and supplied categories require installed local embeddings. Supplied categories take precedence over topic_algorithm and use cosine similarity with overlapping matches. Controls also set input and label exclusions and supporting-chat/day/project thresholds. Returns measured support, source-linked exclusions, provenance and Vega-Lite/native Vega charts. No model key or downloads."
    )]
    async fn analyze_history(
        &self,
        Parameters(input): Parameters<core::insights::analysis::Query>,
    ) -> CallToolResult {
        self.execute(Operation::Analytics(core::insights::Request::Analysis(
            input,
        )))
        .await
    }

    #[tool(
        annotations(read_only_hint = false, destructive_hint = false),
        description = "Save a reflection writeup for a period, replacing the period's previous one. First read the period with analyze_history action reflection; write 3-8 topics naming the period's chats, 1-3 observations and one suggestion, each citing exact quotes from that period's messages, and 2-3 questions. Mash checks every citation and length, counts each topic's share of the period's chats and keeps the writeup until the period's history changes; a rejection names the field to fix. Pass the same nodes as the read, or omit them for all machines."
    )]
    async fn save_reflection(
        &self,
        Parameters(input): Parameters<core::insights::reflection::Save>,
    ) -> CallToolResult {
        self.execute(Operation::Analytics(
            core::insights::Request::ReflectionSave(Box::new(input)),
        ))
        .await
    }
}
