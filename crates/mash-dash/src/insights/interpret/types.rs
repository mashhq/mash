//! Explicitly consented model interpretation of selected canonical history.

use mash_model::provider::Provider;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize, schemars::JsonSchema)]
#[serde(rename_all = "snake_case")]
#[schemars(rename = "InsightsInterpretKind")]
pub enum Kind {
    Sql,
    RepeatedInstructions,
    RecurringProblems,
    OpenQuestions,
    Experiments,
}

#[derive(Debug, Clone, Default, Deserialize, Serialize, schemars::JsonSchema)]
#[serde(default, deny_unknown_fields)]
#[schemars(rename = "InsightsInterpretFilters")]
pub struct Filters {
    pub agents: Vec<Provider>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub exporters: Vec<String>,
    pub projects: Vec<String>,
    pub nodes: Vec<String>,
    pub from: Option<i64>,
    pub to: Option<i64>,
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(rename = "InsightsInterpretRequest")]
pub struct Request {
    pub kind: Kind,
    pub question: String,
    #[serde(default)]
    pub filters: Filters,
    pub consent: bool,
}

#[derive(Debug, Clone, Deserialize, Serialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(rename = "InsightsInterpretEvidence")]
pub struct Evidence {
    pub source_id: String,
    pub chat_id: String,
    pub message_id: String,
    pub quote: String,
}

#[derive(Debug, Clone, Deserialize, Serialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(rename = "InsightsInterpretMeasurement")]
pub struct Measurement {
    pub name: String,
    /// A reported observation, preserved with its unit and experiment context.
    pub value: String,
    pub unit: Option<String>,
}

#[derive(Debug, Clone, Deserialize, Serialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(rename = "InsightsInterpretGroup")]
pub struct Group {
    pub title: String,
    pub summary: String,
    pub evidence: Vec<Evidence>,
    pub measurements: Vec<Measurement>,
}

#[derive(Debug, Deserialize, Serialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(rename = "InsightsInterpretation")]
pub struct Interpretation {
    pub sql: Option<String>,
    pub groups: Vec<Group>,
}

#[derive(Debug, Serialize, schemars::JsonSchema)]
#[schemars(rename = "InsightsInterpretSource")]
pub struct Source {
    pub id: String,
    pub node: String,
}

#[derive(Debug, Serialize, schemars::JsonSchema)]
#[schemars(rename = "InsightsInterpretResponse")]
pub struct Response {
    pub kind: Kind,
    pub model: String,
    pub source_revision: String,
    pub sources: Vec<Source>,
    pub analyzed_messages: usize,
    pub matched_messages: usize,
    pub truncated: bool,
    pub sql: Option<String>,
    pub groups: Vec<Group>,
}
