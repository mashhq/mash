//! Source-linked analysis result data; the application owns its response envelope.
use super::{AnalysisPresentation, Options, TermBasis, TopicMerge, TopicQualification, UnitRef};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Coverage {
    pub selected_units: u64,
    pub empty_units: u64,
    pub eligible_units: u64,
    pub sampled_out_units: u64,
    pub attempted_units: u64,
    pub unusable_units: u64,
    pub analysed_units: u64,
    pub unknown_time_messages: u64,
    pub selected_messages: u64,
    pub text_bytes: u64,
    pub sampled: bool,
    #[serde(default)]
    pub subagent_excluded_units: u64,
    #[serde(default)]
    pub cleaned_empty_units: u64,
    #[serde(default)]
    pub focus_excluded_units: u64,
    #[serde(default)]
    pub unclassified_units: u64,
    #[serde(default)]
    pub acknowledgement_excluded_units: u64,
    /// Of the analysed units, how many are saved memories rather than chats.
    #[serde(default)]
    pub memory_units: u64,
    /// Selected memories whose evidence names a chat that was also
    /// selected: the overlap the both-inputs rule reports instead of
    /// silently deduplicating.
    #[serde(default)]
    pub memory_evidence_overlap_units: u64,
}

#[derive(Debug, Clone, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct PreparedUnit {
    #[serde(rename = "ref")]
    pub reference: UnitRef,
    pub title: String,
    pub content: String,
    pub fingerprint: String,
    pub timestamps: Vec<i64>,
    pub first_message_id: Option<String>,
    #[serde(default)]
    pub project: Option<String>,
    #[serde(default)]
    pub context_refs: Vec<UnitRef>,
}

#[derive(Debug, Clone, Deserialize, Serialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Operation {
    Topics,
    Clusters,
}
#[derive(Debug, Clone, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Provenance {
    pub operation: Operation,
    pub source_revision: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub scope: Option<crate::analytics::QueryScope>,
    #[serde(default, skip_serializing_if = "super::is_zero")]
    pub excluded_undated_messages: u64,
    #[serde(default, skip_serializing_if = "super::is_zero")]
    pub excluded_automated_messages: u64,
    pub sources: Vec<crate::analytics::Source>,
    pub executed_at: String,
    pub run_id: String,
    pub request: Options,
    pub input_fingerprint: String,
    pub algorithm: String,
    pub software: BTreeMap<String, String>,
    pub recipe: String,
    pub embedding_recipe: Option<String>,
    pub embedding_model: Option<String>,
    pub device: String,
    pub precision: String,
    #[serde(default)]
    pub presentation: AnalysisPresentation,
    #[serde(default)]
    pub topic_merges: Vec<TopicMerge>,
}

#[derive(Debug, Clone, Deserialize, Serialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum LabelMethod {
    Keywords,
    Supplied,
}
#[derive(Debug, Clone, Deserialize, Serialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum UngroupedReason {
    DensityNoise,
    InsufficientUnits,
    InsufficientVariation,
}
#[derive(Debug, Clone, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Member {
    #[serde(rename = "ref")]
    pub reference: UnitRef,
    pub title: String,
    pub timestamps: Vec<i64>,
    pub first_message_id: Option<String>,
    pub weight: Option<f64>,
    pub cluster_id: Option<String>,
    pub ungrouped_reason: Option<UngroupedReason>,
    pub x: Option<f64>,
    pub y: Option<f64>,
    #[serde(default)]
    pub project: Option<String>,
    #[serde(default)]
    pub project_known: bool,
    #[serde(default)]
    pub context_refs: Vec<UnitRef>,
}
#[derive(Debug, Clone, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Topic {
    pub id: String,
    pub label: String,
    pub label_method: LabelMethod,
    pub keywords: Vec<String>,
    #[serde(default, deserialize_with = "topic_terms")]
    #[schemars(length(max = 25))]
    pub terms: Vec<TopicTerm>,
    #[serde(default)]
    pub term_basis: TermBasis,
    pub weighted_units: Option<f64>,
    #[serde(default)]
    pub matched_units: Option<u64>,
    #[serde(default)]
    pub signature: Option<String>,
    #[serde(default)]
    pub qualification: Option<TopicQualification>,
    pub representative_units: Vec<UnitRef>,
}

#[derive(Debug, Clone, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct TopicTerm {
    #[schemars(length(min = 1))]
    pub term: String,
    #[schemars(extend("exclusiveMinimum" = 0, "maximum" = 1))]
    pub weight: f64,
}

fn topic_terms<'de, D>(deserializer: D) -> std::result::Result<Vec<TopicTerm>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    let terms = Vec::<TopicTerm>::deserialize(deserializer)?;
    if terms.len() > 25
        || terms.iter().any(|term| {
            term.term.is_empty()
                || !term.weight.is_finite()
                || term.weight <= 0.0
                || term.weight > 1.0
        })
    {
        return Err(serde::de::Error::custom("invalid weighted topic terms"));
    }
    Ok(terms)
}
#[derive(Debug, Clone, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Cluster {
    pub id: String,
    pub label: String,
    pub label_method: LabelMethod,
    pub keywords: Vec<String>,
    pub unit_count: u64,
    pub representative_units: Vec<UnitRef>,
    #[serde(default)]
    pub signature: Option<String>,
}
