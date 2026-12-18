//! Saved single-chart definitions; source-bound results are never persisted.
use super::{Chart, Query, ResultSet, analysis, analysis_result};
use crate::analytics::{QueryScope, Scalar};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

pub use analysis::{AnalysisPresentation, DisplayLabel, WordColor, WordcloudColorMode};

#[derive(Debug, Clone, Deserialize, Serialize, JsonSchema)]
#[serde(tag = "action", rename_all = "snake_case", deny_unknown_fields)]
pub enum Action {
    #[serde(deserialize_with = "list")]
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

fn list<'de, D: serde::Deserializer<'de>>(decoder: D) -> Result<(), D::Error> {
    #[derive(Deserialize)]
    #[serde(deny_unknown_fields)]
    struct Empty {}
    Empty::deserialize(decoder).map(|_| ())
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
    pub selection: Option<QueryScope>,
    pub name: String,
    #[serde(default = "collection")]
    pub collection: String,
    pub sql: Option<String>,
    pub analysis: Option<analysis::Options>,
    #[serde(default)]
    pub analysis_presentation: AnalysisPresentation,
    #[serde(default)]
    pub parameters: BTreeMap<String, Scalar>,
    pub period: Option<Period>,
    #[serde(default = "time_zone")]
    pub time_zone: String,
    #[serde(default, deserialize_with = "chart")]
    // Keep the existing optional schema; a null default makes generated
    // TypeScript require this field on otherwise valid omitted-chart inputs.
    #[schemars(!default)]
    pub chart: Option<Chart>,
    #[serde(default = "yes")]
    pub show_legend: bool,
    #[serde(default)]
    pub refresh: Refresh,
}

fn chart<'de, D: serde::Deserializer<'de>>(decoder: D) -> Result<Option<Chart>, D::Error> {
    // Python report definitions supply these non-null defaults. Keep the
    // generic Chart's existing missing/null wire behavior unchanged.
    #[derive(Deserialize)]
    struct Fields {
        #[serde(default = "vertical")]
        orientation: super::ChartOrientation,
        #[serde(default)]
        overflow: bool,
        #[serde(flatten)]
        chart: Chart,
    }
    const fn vertical() -> super::ChartOrientation {
        super::ChartOrientation::Vertical
    }
    Option::<Fields>::deserialize(decoder).map(|value| {
        value.map(|mut value| {
            value.chart.orientation = Some(value.orientation);
            value.chart.overflow = Some(value.overflow);
            value.chart
        })
    })
}

fn collection() -> String {
    "My reports".to_owned()
}
fn time_zone() -> String {
    "UTC".to_owned()
}
fn yes() -> bool {
    true
}
fn version() -> u32 {
    2
}
fn days() -> u32 {
    30
}

#[derive(Debug, Clone, Deserialize, Serialize, JsonSchema)]
#[serde(tag = "mode", rename_all = "snake_case", deny_unknown_fields)]
#[schemars(rename = "ChartPeriod")]
pub enum Period {
    Fixed {
        start: String,
        end: String,
    },
    Rolling {
        #[serde(default = "days")]
        days: u32,
    },
}

#[derive(Debug, Clone, Default, Deserialize, Serialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Refresh {
    #[default]
    Manual,
    OnOpen,
}

#[derive(Debug, Clone, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Saved {
    #[serde(default = "version")]
    pub format_version: u32,
    pub id: String,
    pub revision: u64,
    pub created_at: String,
    pub updated_at: String,
    pub definition: Definition,
    pub result: Option<ReportResult>,
    #[serde(default = "yes")]
    pub needs_refresh: bool,
}

#[derive(Debug, Clone, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Reports {
    #[serde(default)]
    pub reports: Vec<Saved>,
    pub deleted: Option<String>,
    pub resolved_analysis: Option<analysis::Options>,
    pub resolved_revision: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub resolved_query: Option<Query>,
}

#[derive(Debug, Clone, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields, untagged)]
pub enum ReportResult {
    Query(Box<ResultSet>),
    Analysis(Box<analysis_result::Result>),
}
