//! Saved report definitions share the query engine's versioned contract.
use super::{Chart, ResultSet, Scalar, analysis};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
#[path = "report_runtime.rs"]
mod runtime;
pub(super) use runtime::run;

pub(super) fn directory(configuration: &crate::config::ResolvedConfig) -> std::path::PathBuf {
    let target = configuration
        .shared
        .as_ref()
        .map(|server| (&server.api_url, &server.group_id));
    let identity = format!("{target:?}");
    let mut directory = configuration.path.as_os_str().to_owned();
    directory.push(".insights-reports");
    std::path::PathBuf::from(directory).join(blake3::hash(identity.as_bytes()).to_hex().as_str())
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
    pub nodes: Option<Vec<String>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub selection: Option<crate::analytics::QueryScope>,
    pub name: String,
    pub collection: String,
    pub sql: Option<String>,
    pub analysis: Option<analysis::Options>,
    #[serde(default)]
    pub analysis_presentation: AnalysisPresentation,
    #[serde(default)]
    pub parameters: BTreeMap<String, Scalar>,
    pub period: Option<Period>,
    pub time_zone: String,
    pub chart: Option<Chart>,
    pub show_legend: bool,
    pub refresh: Refresh,
}

pub use mash_protocol::insights::analysis::{
    AnalysisPresentation, DisplayLabel, WordColor, WordcloudColorMode,
};

#[derive(Debug, Clone, Deserialize, Serialize, JsonSchema)]
#[serde(tag = "mode", rename_all = "snake_case", deny_unknown_fields)]
#[schemars(rename = "ChartPeriod")]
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
    pub result: Option<ReportResult>,
    pub needs_refresh: bool,
}

#[derive(Debug, Clone, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Reports {
    pub reports: Vec<Saved>,
    pub deleted: Option<String>,
    pub resolved_analysis: Option<analysis::Options>,
    pub resolved_revision: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub resolved_query: Option<super::Query>,
}

#[derive(Debug, Clone, Deserialize, Serialize, JsonSchema)]
#[serde(untagged)]
pub enum ReportResult {
    Query(Box<ResultSet>),
    Analysis(Box<analysis::Result>),
}

#[cfg(test)]
#[path = "report_preservation_tests.rs"]
mod preservation_tests;
