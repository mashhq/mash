//! Query tool inputs.
use rmcp::schemars;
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
