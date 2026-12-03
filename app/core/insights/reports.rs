//! Saved report definitions share the query engine's versioned contract.
use super::{Chart, ResultSet, Scalar};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

pub(super) fn directory(database: &std::path::Path) -> std::path::PathBuf {
    let mut name = database.file_name().unwrap_or_default().to_os_string();
    name.push(".insights-reports");
    database.with_file_name(name)
}

#[derive(Debug, Clone, Deserialize, Serialize, JsonSchema)]
#[serde(tag = "action", rename_all = "snake_case", deny_unknown_fields)]
pub enum Action {
    List,
    Get {
        id: String,
    },
    Save {
        definition: Box<Definition>,
        id: Option<String>,
        expected_revision: Option<u64>,
    },
    Delete {
        id: String,
        expected_revision: u64,
    },
    Duplicate {
        id: String,
        expected_revision: u64,
        name: String,
    },
    Refresh {
        id: String,
        expected_revision: u64,
    },
}
impl Action {
    pub fn writes(&self) -> bool {
        !matches!(self, Self::List | Self::Get { .. })
    }
}

#[derive(Debug, Clone, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Definition {
    #[serde(default)]
    pub scope: super::Scope,
    pub name: String,
    pub collection: String,
    pub sql: String,
    #[serde(default)]
    pub parameters: BTreeMap<String, Scalar>,
    pub period: Option<Period>,
    pub time_zone: String,
    pub chart: Option<Chart>,
    pub show_legend: bool,
    pub refresh: Refresh,
}

#[derive(Debug, Clone, Deserialize, Serialize, JsonSchema)]
#[serde(tag = "mode", rename_all = "snake_case", deny_unknown_fields)]
pub enum Period {
    Fixed { start: String, end: String },
    Rolling { days: u32 },
}

#[derive(Debug, Clone, Deserialize, Serialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Refresh {
    Manual,
    OnOpen,
}

#[derive(Debug, Clone, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Saved {
    pub format_version: u32,
    pub id: String,
    pub revision: u64,
    pub created_at: String,
    pub updated_at: String,
    pub definition: Definition,
    pub result: Option<ResultSet>,
    pub needs_refresh: bool,
}

#[derive(Debug, Clone, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Reports {
    pub reports: Vec<Saved>,
    pub deleted: Option<String>,
}
