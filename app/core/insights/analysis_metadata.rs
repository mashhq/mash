//! Defaulted result metadata for controls and source-linked exclusions.
use super::{Member, ProjectionMethod};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Default, Deserialize, Serialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct PreparationChanges {
    pub removed_paths: u64,
    pub removed_terms: u64,
    pub repeated_paragraphs: u64,
    pub runtime_notices: u64,
    pub affected_units: u64,
    pub acknowledgement_messages: u64,
    pub contextualized_units: u64,
    pub context_unavailable_units: u64,
}

#[derive(Debug, Clone, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Guidance {
    pub key: String,
    pub content: String,
    pub fingerprint: String,
}

#[derive(Debug, Clone, Default, Deserialize, Serialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ScoreKind {
    #[default]
    Mixture,
    CosineSimilarity,
    Assignment,
}

#[derive(Debug, Clone, Deserialize, Serialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum QualificationStatus {
    Qualified,
    Excluded,
}

#[derive(Debug, Clone, Deserialize, Serialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum QualificationReason {
    MinUnits,
    MinChats,
    MinDays,
    MinProjects,
}

#[derive(Debug, Clone, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct TopicQualification {
    pub status: QualificationStatus,
    pub chats: u64,
    pub days: u64,
    pub projects: u64,
    pub units: u64,
    pub threshold: f64,
    pub reasons: Vec<QualificationReason>,
    #[serde(default = "projects_complete")]
    pub projects_complete: bool,
}

const fn projects_complete() -> bool {
    true
}

#[derive(Debug, Clone, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct TopicMerge {
    pub parent_run_id: String,
    pub topic_ids: Vec<String>,
    pub merged_topic_id: String,
    pub label: String,
    pub score_aggregation: ScoreAggregation,
    #[serde(default)]
    pub term_aggregation: TermAggregation,
}

#[derive(Debug, Clone, Deserialize, Serialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ScoreAggregation {
    Sum,
    Maximum,
}

#[derive(Debug, Clone, Default, Deserialize, Serialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum TermAggregation {
    #[default]
    SupportWeightedStoredTerms,
}

#[derive(Debug, Clone, Default, Deserialize, Serialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum TermBasis {
    #[default]
    Model,
    MergedStoredTerms,
}

#[derive(Debug, Clone, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct FocusExcluded {
    pub member: Member,
    pub similarity: f64,
}

#[derive(Debug, Clone, Deserialize, Serialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct Projection {
    pub method: ProjectionMethod,
    pub seed: u32,
    pub perplexity: Option<f64>,
    pub fitted: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reason: Option<ProjectionReason>,
}

impl Default for Projection {
    fn default() -> Self {
        Self {
            method: ProjectionMethod::default(),
            seed: 0,
            perplexity: None,
            fitted: true,
            reason: None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ProjectionReason {
    InsufficientUnits,
    InsufficientVariation,
}
