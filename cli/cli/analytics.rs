//! Read-only query flags.
#[derive(Debug, Clone, clap::Args)]
pub(super) struct Query {
    /// SQL to run; the connection is read-only and bounded.
    #[arg(long, required_unless_present_any = ["request", "analytics_source"], conflicts_with_all = ["request", "analytics_source"])]
    pub(super) sql: Option<String>,
    /// Complete read-only canonical snapshot for Mashlytics, with source revisions.
    #[arg(long, conflicts_with_all = ["sql", "request", "limit", "node"])]
    pub(super) analytics_source: bool,
    /// Typed request as JSON, e.g.
    /// '{"target":"messages","filter":{"provider":"codex"},"limit":20}'.
    #[arg(long, conflicts_with = "sql")]
    pub(super) request: Option<String>,
    /// Maximum rows returned in --sql mode; --request carries its own.
    #[arg(long)]
    pub(super) limit: Option<usize>,
    /// Query the configured shared index instead of local silver. Requires
    /// --request; SQL is never sent to the server.
    #[arg(long, conflicts_with = "sql")]
    pub(super) shared: bool,
    /// Shared node to read; defaults to this node and must belong to the
    /// token's group. Requires --shared.
    #[arg(long, requires = "shared")]
    pub(super) node: Option<String>,
    /// Wall-clock budget in seconds for local queries.
    #[arg(long, default_value_t = 10)]
    pub(super) timeout_seconds: u64,
}
