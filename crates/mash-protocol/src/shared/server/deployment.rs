//! Bounded operator-process reports shared by the candidate server and host.
use serde::{Deserialize, Serialize};

/// A checked migration ledger, with no history, credentials or SQL in it.
/// Pending versions still require rehearsal on a disposable database clone.
#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct DatabasePreflight {
    pub installed_schema: Option<i64>,
    pub candidate_schema: i64,
    pub pending_migrations: Vec<i64>,
}
