//! Read-only service query flags.
#[derive(Debug, Clone, clap::Args)]
pub(super) struct Query {
    /// PostgreSQL SELECT over the documented Insights views.
    #[arg(long, required_unless_present_any = ["request", "insights_request"], conflicts_with_all = ["request", "insights_request"])]
    pub(super) sql: Option<String>,
    /// Typed Insights request on standard input, used by the Python SDK.
    #[arg(long, hide = true, conflicts_with_all = ["sql", "request", "limit", "node"])]
    pub(super) insights_request: bool,
    /// Declarative query as JSON.
    #[arg(long, conflicts_with_all = ["sql", "insights_request"])]
    pub(super) request: Option<String>,
    /// Maximum SQL result rows.
    #[arg(long, value_parser = clap::value_parser!(u32).range(1..=100_000))]
    pub(super) limit: Option<u32>,
    /// Machine to query. SQL defaults to every authorized machine.
    #[arg(long)]
    pub(super) node: Option<String>,
    /// SQL execution budget in seconds.
    #[arg(long, default_value_t = 10, value_parser = clap::value_parser!(u32).range(1..=120))]
    pub(super) timeout_seconds: u32,
}

pub(super) fn input() -> Result<mash_app::core::insights::Request, crate::AppError> {
    use std::io::Read;
    const MAX_BYTES: u64 = 64_000_000;
    let mut input = Vec::new();
    std::io::stdin()
        .take(MAX_BYTES + 1)
        .read_to_end(&mut input)
        .map_err(crate::AppError::io)?;
    if input.len() as u64 > MAX_BYTES {
        return Err(crate::AppError::usage(
            "analytical input exceeds its byte limit",
        ));
    }
    serde_json::from_slice(&input).map_err(|_| crate::AppError::usage("invalid analytical input"))
}
