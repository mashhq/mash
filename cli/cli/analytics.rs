//! Read-only query flags.
#[derive(Debug, Clone, clap::Args)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "Clap checks mutually exclusive transport flags before conversion to typed operations"
)]
pub(super) struct Query {
    /// SQL to run; the connection is read-only and bounded.
    #[arg(long, required_unless_present_any = ["request", "analytics_source", "analytics_embeddings", "analytics_selection", "analytics_scope", "analytics_plan"], conflicts_with_all = ["request", "analytics_source", "analytics_embeddings", "analytics_selection", "analytics_scope", "analytics_plan"])]
    pub(super) sql: Option<String>,
    /// Complete read-only canonical snapshot for Mash Insights, with source revisions.
    #[arg(long, conflicts_with_all = ["sql", "request", "limit", "node"])]
    pub(super) analytics_source: bool,
    /// Internal bounded installed-model embedding transport for Mash Insights.
    #[arg(long, hide = true, conflicts_with_all = ["sql", "request", "analytics_source", "limit", "node", "shared"])]
    pub(super) analytics_embeddings: bool,
    /// Internal canonical dialogue selection for Mash Insights.
    #[arg(long, hide = true, conflicts_with_all = ["sql", "request", "analytics_source", "analytics_embeddings", "limit", "node"])]
    pub(super) analytics_selection: bool,
    /// Internal canonical SQL snapshot scope, supplied on stdin.
    #[arg(long, hide = true, conflicts_with_all = ["sql", "request", "analytics_source", "analytics_embeddings", "analytics_selection", "limit", "node"])]
    pub(super) analytics_scope: bool,
    /// Internal canonical SQL table selection, supplied on stdin.
    #[arg(long, hide = true, conflicts_with_all = ["sql", "request", "analytics_source", "analytics_embeddings", "analytics_selection", "analytics_scope", "limit", "node"])]
    pub(super) analytics_plan: bool,
    /// Typed request as JSON, e.g.
    /// '{"target":"messages","filter":{"provider":"codex"},"limit":20}'.
    #[arg(long, conflicts_with = "sql")]
    pub(super) request: Option<String>,
    /// Maximum rows returned in --sql mode; --request carries its own.
    #[arg(long)]
    pub(super) limit: Option<usize>,
    /// Read the configured shared index with --request or --analytics-source.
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

pub(super) fn embeddings() -> Result<mash_app::core::insights::embeddings::Input, crate::AppError> {
    read_input(64_000_000)
}

pub(super) fn selection() -> Result<mash_app::analytics::Selection, crate::AppError> {
    read_input(60 * 1024)
}

pub(super) fn scope() -> Result<mash_app::analytics::SnapshotScope, crate::AppError> {
    read_input(60 * 1024)
}

pub(super) fn plan() -> Result<mash_app::analytics::ReadPlan, crate::AppError> {
    read_input(60 * 1024)
}

fn read_input<T: serde::de::DeserializeOwned>(max_bytes: u64) -> Result<T, crate::AppError> {
    use std::io::Read;
    let mut input = Vec::new();
    std::io::stdin()
        .take(max_bytes + 1)
        .read_to_end(&mut input)
        .map_err(crate::AppError::io)?;
    if input.len() as u64 > max_bytes {
        return Err(crate::AppError::usage(
            "analytical input exceeds its byte limit",
        ));
    }
    serde_json::from_slice(&input).map_err(|_| crate::AppError::usage("invalid analytical input"))
}
