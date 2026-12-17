//! Analytical rows and renderer-neutral hints shared by clients and the service.
use super::Chart;
use crate::analytics::{Column, Provenance as QueryProvenance, Scalar};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ResultSet {
    pub columns: Vec<Column>,
    pub rows: Vec<Vec<Scalar>>,
    pub truncated: bool,
    pub provenance: Provenance,
    pub visualization: Option<Chart>,
    pub warnings: Vec<String>,
}

#[derive(Debug, Clone, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[serde(untagged)]
pub enum Provenance {
    Query(Box<QueryProvenance>),
    Analysis(Box<super::analysis::Provenance>),
}

#[cfg(test)]
#[path = "result_tests.rs"]
mod tests;
