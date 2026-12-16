//! Typed analytical selections and results shared by dashboard and MCP.
use super::super::{ResultSet, embeddings};
use super::{
    Controls, FocusExcluded, Guidance, PreparationChanges, ProjectTimeline, Projection, ScoreKind,
    TermBasis, TopicMerge, TopicQualification,
};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Debug, Clone, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Query {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub nodes: Option<Vec<String>>,
    pub request: Options,
}

#[derive(Debug, Clone, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct UnitRef {
    pub source_id: String,
    pub chat_id: String,
    pub turn_id: Option<String>,
}

#[derive(Debug, Clone, Default, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Selection {
    pub chats: Option<Vec<ChatRef>>,
    pub turns: Option<Vec<TurnRef>>,
    pub start: Option<String>,
    pub end: Option<String>,
    pub projects: Option<Vec<String>>,
    pub agents: Option<Vec<crate::provider::Provider>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub exporters: Option<Vec<String>>,
    pub sources: Option<Vec<String>>,
    #[serde(default)]
    pub exclude_subagents: bool,
    /// Chats under any of these topics (`topics.topic_id`, at any level).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub topics: Option<Vec<String>>,
    /// Chats whose choices name any of these subjects (`subjects.subject_id`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub subjects: Option<Vec<String>>,
}

#[derive(Debug, Clone, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ChatRef {
    pub source_id: String,
    pub chat_id: String,
}

#[derive(Debug, Clone, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct TurnRef {
    pub source_id: String,
    pub chat_id: String,
    pub turn_id: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Action {
    Preview,
    Prepare,
    Topics,
    Clusters,
    /// The period's reflection: Mash's facts and its saved writeup, if any.
    Reflection,
}
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Unit {
    #[default]
    Chat,
    Turn,
}
#[derive(Debug, Clone, Copy, Default, Deserialize, Serialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Text {
    #[default]
    User,
    Dialogue,
}

#[derive(Debug, Clone, Deserialize, Serialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct Limits {
    pub max_units: u32,
    pub max_text_bytes: u32,
    pub timeout_ms: u32,
    pub max_response_bytes: u32,
}
impl Default for Limits {
    fn default() -> Self {
        Self {
            max_units: 10_000,
            max_text_bytes: 8_000_000,
            timeout_ms: 120_000,
            max_response_bytes: 1_000_000,
        }
    }
}

#[derive(Debug, Clone, Default, Deserialize, Serialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Automatic {
    #[default]
    Auto,
}
#[derive(Debug, Clone, Deserialize, Serialize, JsonSchema)]
#[serde(untagged)]
pub enum GroupCount {
    Fixed(u32),
    Automatic(Automatic),
}
impl Default for GroupCount {
    fn default() -> Self {
        Self::Automatic(Automatic::Auto)
    }
}
#[derive(Debug, Clone, Default, Deserialize, Serialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Recipe {
    #[default]
    Configured,
}
#[derive(Debug, Clone, Default, Deserialize, Serialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct Embeddings {
    pub recipe: Recipe,
    pub device: embeddings::Device,
}

#[derive(Debug, Clone, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Options {
    pub action: Action,
    #[serde(default)]
    pub unit: Unit,
    #[serde(default)]
    pub text: Text,
    #[serde(default)]
    pub selection: Selection,
    pub sample_size: Option<u32>,
    #[serde(default)]
    pub seed: u32,
    #[serde(default)]
    pub limits: Limits,
    #[serde(default = "topic_count")]
    pub topic_count: GroupCount,
    #[serde(default)]
    pub group_count: GroupCount,
    #[serde(default)]
    pub embeddings: Embeddings,
    #[serde(default)]
    pub controls: Controls,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub timeline: Option<super::TimelineOptions>,
    /// The IANA zone days are counted in, normally the node's home zone
    /// (`[analytics] time_zone`): a reflection's local days, and for Themes
    /// the days a theme is supported on and the project timeline's day, week
    /// and month bins. Required for reflections; elsewhere absent means UTC.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub time_zone: Option<String>,
}
pub(in crate::core::insights) const fn topic_count() -> GroupCount {
    GroupCount::Fixed(8)
}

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
    #[serde(default, skip_serializing_if = "super::super::types::is_zero")]
    pub excluded_undated_messages: u64,
    #[serde(default, skip_serializing_if = "super::super::types::is_zero")]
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
    pub presentation: super::super::reports::AnalysisPresentation,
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

#[derive(Debug, Clone, Deserialize, Serialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum Result {
    Preview {
        source_revision: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        scope: Option<crate::analytics::QueryScope>,
        #[serde(default, skip_serializing_if = "super::super::types::is_zero")]
        excluded_undated_messages: u64,
        #[serde(default, skip_serializing_if = "super::super::types::is_zero")]
        excluded_automated_messages: u64,
        unit: Unit,
        text: Text,
        coverage: Coverage,
        sources: Vec<crate::analytics::Source>,
        /// What the runtime says about the selection; it always sends the list.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        warnings: Vec<String>,
        #[serde(default)]
        preparation_changes: PreparationChanges,
    },
    Prepare {
        source_revision: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        scope: Option<crate::analytics::QueryScope>,
        #[serde(default, skip_serializing_if = "super::super::types::is_zero")]
        excluded_undated_messages: u64,
        #[serde(default, skip_serializing_if = "super::super::types::is_zero")]
        excluded_automated_messages: u64,
        unit: Unit,
        text: Text,
        coverage: Coverage,
        sources: Vec<crate::analytics::Source>,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        warnings: Vec<String>,
        units: Vec<PreparedUnit>,
        #[serde(default)]
        acknowledgement_excluded: Vec<PreparedUnit>,
        #[serde(default)]
        guidance: Vec<Guidance>,
        #[serde(default)]
        preparation_changes: PreparationChanges,
    },
    Topics {
        format_version: u32,
        run_id: String,
        unit: Unit,
        text: Text,
        topics: Vec<Topic>,
        units: Vec<Member>,
        topic_weights: BTreeMap<String, Vec<f64>>,
        coverage: Coverage,
        provenance: Provenance,
        warnings: Vec<String>,
        charts: BTreeMap<String, ResultSet>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        phases: Option<Box<ProjectTimeline>>,
        #[serde(default)]
        score_kind: ScoreKind,
        #[serde(default)]
        unclassified: Vec<Member>,
        #[serde(default)]
        acknowledgement_excluded: Vec<Member>,
        #[serde(default)]
        focus_excluded: Vec<FocusExcluded>,
        #[serde(default)]
        preparation_changes: PreparationChanges,
    },
    Clusters {
        format_version: u32,
        run_id: String,
        unit: Unit,
        text: Text,
        clusters: Vec<Cluster>,
        ungrouped_count: u64,
        membership: Vec<Member>,
        coverage: Coverage,
        provenance: Provenance,
        warnings: Vec<String>,
        charts: BTreeMap<String, ResultSet>,
        #[serde(default)]
        projection: Projection,
        #[serde(default)]
        acknowledgement_excluded: Vec<Member>,
        #[serde(default)]
        focus_excluded: Vec<FocusExcluded>,
        #[serde(default)]
        preparation_changes: PreparationChanges,
    },
    ReflectionResult(Box<super::super::reflection::Reflection>),
}
