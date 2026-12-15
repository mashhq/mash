//! The bounded SQL request and result shared by HTTP, CLI and the Python SDK.
use super::{QueryScope, Source};
use crate::AppError;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Debug, Clone, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Query {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub nodes: Option<Vec<String>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub selection: Option<QueryScope>,
    pub sql: String,
    #[serde(default)]
    pub parameters: BTreeMap<String, Scalar>,
    #[serde(default)]
    pub limits: Limits,
}

impl Query {
    pub(super) fn validate(&self) -> Result<(), AppError> {
        let broken = if self.sql.trim().is_empty() {
            Some("the query is empty; provide one SELECT query")
        } else if self.sql.len() > 100_000 {
            Some("the query exceeds 100,000 bytes")
        } else if self.parameters.len() > 1000 {
            Some("a query takes at most 1000 parameters")
        } else if !(1..=100_000).contains(&self.limits.max_rows) {
            Some("the row limit must be between 1 and 100000")
        } else if !(1024..=16_000_000).contains(&self.limits.max_bytes) {
            Some("the byte limit must be between 1024 and 16000000")
        } else if !(1..=120_000).contains(&self.limits.timeout_ms) {
            Some("the time limit must be between 1 ms and 120 s")
        } else if self
            .parameters
            .values()
            .any(|value| matches!(value, Scalar::Number(number) if !number.is_finite()))
        {
            Some("a number parameter must be finite")
        } else {
            None
        };
        if let Some(message) = broken {
            return Err(AppError::usage(message));
        }
        if let Some(selection) = &self.selection {
            selection.validate()?;
        }
        if let Some(nodes) = &self.nodes {
            if nodes.len() > 1024 {
                return Err(AppError::usage(
                    "analytics machine selection exceeds 1024 machines",
                ));
            }
            for node in nodes {
                crate::shared::validation::valid_id(node)?;
            }
        }
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Deserialize, Serialize, JsonSchema)]
#[serde(untagged)]
pub enum Scalar {
    Null,
    Boolean(bool),
    Integer(i64),
    Number(f64),
    Text(String),
}

#[derive(Debug, Clone, Deserialize, Serialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct Limits {
    pub max_rows: u32,
    pub max_bytes: u32,
    pub timeout_ms: u32,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            max_rows: 1000,
            max_bytes: 1_000_000,
            timeout_ms: 10_000,
        }
    }
}

#[derive(Debug, Clone, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Column {
    pub name: String,
    #[serde(rename = "type")]
    pub kind: String,
}

#[derive(Debug, Clone, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ResultSet {
    pub columns: Vec<Column>,
    pub rows: Vec<Vec<Scalar>>,
    pub truncated: bool,
    pub provenance: Provenance,
    pub warnings: Vec<String>,
}

#[derive(Debug, Clone, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Provenance {
    pub source_revision: String,
    pub sources: Vec<Source>,
    pub sql: String,
    pub parameters: BTreeMap<String, Scalar>,
    pub executed_at: String,
    pub scope: Option<QueryScope>,
    pub excluded_undated_messages: u64,
    /// The derived fields the query read, and how many of its selected
    /// chats have each from the current rule. Empty when it read none.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub coverage: Vec<FieldCoverage>,
}

/// How many selected chats have a derived field, by state: `current` from
/// the current rule, `stale` from an older one, `missing` from none yet;
/// `excluded` and `failed` belong to fields a person or a run decides.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct FieldCoverage {
    pub field: String,
    pub chats: u64,
    #[serde(default)]
    pub current: u64,
    #[serde(default)]
    pub stale: u64,
    #[serde(default)]
    pub missing: u64,
    #[serde(default)]
    pub excluded: u64,
    #[serde(default)]
    pub failed: u64,
}
