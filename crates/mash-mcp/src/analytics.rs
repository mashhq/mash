//! Analytical tools share the application's typed source and execution boundary.
use super::{Mash, Operation, core};
use rmcp::schemars;
use rmcp::{handler::server::wrapper::Parameters, model::CallToolResult, tool, tool_router};
use serde::Deserialize;

#[derive(Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub(super) struct QuerySilver {
    /// Typed, declarative query. Preferred over sql: it cannot name tables,
    /// columns or SQL fragments and works the same way for shared silver.
    pub(super) request: Option<crate::silver_query::Request>,
    /// One read-only SQL statement over local silver. Local diagnostics only.
    pub(super) sql: Option<String>,
    /// Query the configured shared index instead of local silver. Requires
    /// request; SQL is never sent to another machine.
    #[serde(default)]
    pub(super) shared: bool,
    /// Shared node to read; defaults to this node and must belong to the
    /// token's group. Requires shared.
    #[serde(default)]
    pub(super) node: Option<String>,
    /// Maximum rows in sql mode; request carries its own limit.
    pub(super) limit: Option<usize>,
}

#[derive(Deserialize, serde::Serialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub(super) struct View {
    /// Copy lookup.view from a search hit or `list_chats` row; id is a message ID, not a chat ID.
    pub(super) id: String,
    /// Number of adjacent messages on each side (default 0); message bodies are never truncated.
    pub(super) context: Option<u32>,
    /// Publishing node ID only for evidence retrieved from the shared index.
    /// Omit for local evidence, even when it includes this machine's `node_id`.
    pub(super) shared: Option<String>,
}

#[tool_router(router = analytics_router, vis = "pub(super)")]
impl Mash {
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
        description = "Discover themes or cluster related chats and turns from canonical dialogue. Preview the selected scope first. Choose NMF or LDA for overlapping word-based themes, or BERTopic for semantic topic assignments. BERTopic topic_count accepts auto for density-based discovery with unclassified units or an integer for fixed-count grouping. BERTopic, clusters, focus and supplied categories require installed local embeddings. Supplied categories take precedence over topic_algorithm and use cosine similarity with overlapping matches. Controls also set input and label exclusions and supporting-chat/day/project thresholds. Returns measured support, source-linked exclusions, provenance and Vega-Lite/native Vega charts. No model key or downloads."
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
}
