//! The operator's diagnosis of the history database, printed without
//! serving. It reads with the server's own credential and never migrates.
use std::path::Path;

use mash_model::AppError;
use mash_protocol::shared::server::configuration;

/// Verify this candidate's migration ledger without starting or migrating.
pub async fn preflight_database(path: &Path) -> Result<(), AppError> {
    let config = configuration::load(path).await?;
    let report = mash_history::history::preflight_database(&config.database_url()?).await?;
    crate::write_json(&mut std::io::stdout(), &report)
}

/// Apply this candidate's startup migrations to an explicitly named clone.
pub async fn rehearse_database(path: &Path) -> Result<(), AppError> {
    let config = configuration::load(path).await?;
    let report = mash_history::history::rehearse_database(&config.database_url()?).await?;
    crate::write_json(&mut std::io::stdout(), &report)
}

/// Print the statements that took the history database the most time since
/// their statistics were last reset (by a forget, a usage clear or a
/// restart that lost them), with PostgreSQL's normalized text. That text is
/// history: it is for the person who runs this server, and no route serves it.
pub async fn top_statements(path: &Path, limit: i64) -> Result<(), AppError> {
    let config = configuration::load(path).await?;
    let report = mash_history::history::top_statements(&config.database_url()?, limit).await?;
    crate::write_json(&mut std::io::stdout(), &report)
}
