//! Derived, dated topic evidence carried through live and saved analyses.
use super::{Coverage, Provenance};
use crate::AppError;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Deserialize, Serialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct TimelineOptions {
    pub interval: TimelineInterval,
    #[schemars(range(min = 0, max = 1))]
    pub min_share: f64,
    #[schemars(range(min = 1, max = 100_000))]
    pub min_units: u32,
}

impl Default for TimelineOptions {
    fn default() -> Self {
        Self {
            interval: TimelineInterval::Week,
            min_share: 0.15,
            min_units: 1,
        }
    }
}

impl TimelineOptions {
    pub(super) fn validate(&self, action: super::Action) -> std::result::Result<(), AppError> {
        if action != super::Action::Topics
            || !self.min_share.is_finite()
            || !(0.0..=1.0).contains(&self.min_share)
            || !(1..=100_000).contains(&self.min_units)
        {
            return Err(AppError::usage("invalid project timeline request"));
        }
        Ok(())
    }
}

#[derive(Debug, Clone, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ProjectTimeline {
    pub kind: TimelineKind,
    pub format_version: u32,
    pub run_id: String,
    pub interval: TimelineInterval,
    #[schemars(range(min = 0, max = 1))]
    pub min_share: f64,
    #[schemars(range(min = 1, max = 100_000))]
    pub min_units: u32,
    #[schemars(length(max = 10_000))]
    pub phases: Vec<ProjectPhase>,
    #[schemars(length(max = 10_000))]
    pub markers: Vec<FocusChange>,
    #[schemars(length(max = 10_000))]
    pub gaps: Vec<TimelineGap>,
    #[schemars(length(max = 10_000))]
    pub activity: Vec<TimelineActivity>,
    pub coverage: TimelineCoverage,
    pub analysis_coverage: Coverage,
    pub warnings: Vec<String>,
    pub provenance: Provenance,
}

#[derive(Debug, Clone, Deserialize, Serialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum TimelineKind {
    ProjectTimeline,
}

#[derive(Debug, Clone, Deserialize, Serialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum TimelineInterval {
    Day,
    Week,
    Month,
}

#[derive(Debug, Clone, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ProjectPhase {
    pub id: String,
    pub topic_id: String,
    pub signature: String,
    pub label: String,
    pub topic_label: String,
    pub start: String,
    pub end: String,
    #[schemars(length(max = 100_000))]
    pub unit_indices: Vec<usize>,
    #[schemars(length(max = 10_000))]
    pub activity: Vec<PhaseActivity>,
}

#[derive(Debug, Clone, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct PhaseActivity {
    pub period: String,
    pub end: String,
    pub unit_count: u64,
    pub support: f64,
    #[schemars(range(min = 0, max = 1))]
    pub share: f64,
}

#[derive(Debug, Clone, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct TimelineActivity {
    pub period: String,
    pub end: String,
    pub unit_count: u64,
    pub chat_count: u64,
}

#[derive(Debug, Clone, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct FocusChange {
    pub kind: FocusChangeKind,
    pub period: String,
    pub from_topic_id: String,
    pub to_topic_id: String,
    #[schemars(length(max = 100_000))]
    pub unit_indices: Vec<usize>,
}

#[derive(Debug, Clone, Deserialize, Serialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum FocusChangeKind {
    FocusChange,
}

#[derive(Debug, Clone, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct TimelineGap {
    pub start: String,
    pub end: String,
    pub label: TimelineGapLabel,
}

#[derive(Debug, Clone, Deserialize, Serialize, JsonSchema)]
pub enum TimelineGapLabel {
    #[serde(rename = "No analysed conversations")]
    NoAnalysedConversations,
}

#[derive(Debug, Clone, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct TimelineCoverage {
    pub analysed_units: u64,
    pub dated_units: u64,
    pub undated_units: u64,
    pub unknown_time_messages: u64,
    pub start: Option<String>,
    pub end: Option<String>,
    pub sampled: bool,
}
