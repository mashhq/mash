//! The bounded SQL request and result shared by HTTP, CLI and the Python SDK.
use crate::AppError;
use mash_storage::analytics::{SnapshotScope, Source};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Debug, Clone, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Query {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub nodes: Option<Vec<String>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub selection: Option<SnapshotScope>,
    pub sql: String,
    #[serde(default)]
    pub parameters: BTreeMap<String, Scalar>,
    #[serde(default)]
    pub limits: Limits,
}

impl Query {
    pub(super) fn validate(&self) -> Result<(), AppError> {
        if self.sql.is_empty()
            || self.sql.len() > 100_000
            || self.parameters.len() > 1000
            || !(1..=100_000).contains(&self.limits.max_rows)
            || !(1024..=16_000_000).contains(&self.limits.max_bytes)
            || !(1..=120_000).contains(&self.limits.timeout_ms)
            || self
                .parameters
                .values()
                .any(|value| matches!(value, Scalar::Number(number) if !number.is_finite()))
        {
            return Err(AppError::usage(
                "analytics request exceeds its SQL, parameter or execution limits",
            ));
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
    pub scope: Option<SnapshotScope>,
    pub excluded_undated_messages: u64,
}
