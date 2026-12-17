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

/// Private deployment receipt. Promotion is durable before requests are admitted.
#[derive(Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct DeploymentGate {
    pub revision: String,
    pub operation: String,
    pub probe_token: String,
    pub phase: DeploymentPhase,
}

#[derive(Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum DeploymentPhase {
    Pending,
    Active,
}
