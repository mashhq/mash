//! Explicitly consented model interpretation of selected canonical history.

use mash_model::{AppError, provider::Provider};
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

#[derive(Debug, Deserialize, Serialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(rename = "InsightsInterpretRequest")]
pub struct Request {
    pub kind: Kind,
    pub question: String,
    #[serde(default)]
    pub filters: Filters,
    pub consent: bool,
}

impl Request {
    pub fn validate(&self) -> Result<(), AppError> {
        if !self.consent {
            return Err(AppError::usage(
                "Confirm sending this question and selected dialogue to your configured model service.",
            ));
        }
        if self.question.trim().is_empty() || self.question.chars().count() > 4000 {
            return Err(AppError::usage(
                "Provide a question of 1 to 4000 characters.",
            ));
        }
        let filters = &self.filters;
        if filters.agents.len() > Provider::ALL.len()
            || filters.exporters.len() > 100
            || filters
                .exporters
                .iter()
                .any(|name| !mash_model::provider::valid_exporter(name))
            || filters.projects.len() > 100
            || filters.nodes.len() > 100
            || filters
                .projects
                .iter()
                .chain(&filters.nodes)
                .any(|value| value.len() > 1000)
            || filters
                .from
                .zip(filters.to)
                .is_some_and(|(from, to)| from >= to)
        {
            return Err(AppError::usage("Invalid analytical source filters."));
        }
        Ok(())
    }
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

#[derive(Debug, Deserialize, Serialize, schemars::JsonSchema)]
#[schemars(rename = "InsightsInterpretSource")]
pub struct Source {
    pub id: String,
    pub node: String,
}

#[derive(Debug, Deserialize, Serialize, schemars::JsonSchema)]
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
