//! Built-in, pinned chart and saved question definition leaves.
use super::{enabled, reports};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

pub use crate::insights::document_sections::ReportSectionKind;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ReportSectionWidth {
    #[default]
    Normal,
    Wide,
}

/// A question may read beyond the report's calendar period while keeping
/// its project, agent, machine and other history filters.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum QuestionPeriod {
    #[default]
    Report,
    AllHistory,
}

impl QuestionPeriod {
    #[expect(
        clippy::trivially_copy_pass_by_ref,
        reason = "Serde skip predicates receive references"
    )]
    fn is_report(&self) -> bool {
        *self == Self::Report
    }
}

#[derive(Debug, Clone, Deserialize, Serialize, JsonSchema)]
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
pub enum ReportSection {
    Builtin {
        id: String,
        kind: ReportSectionKind,
        #[serde(default = "enabled")]
        enabled: bool,
        #[serde(default)]
        width: ReportSectionWidth,
    },
    Chart {
        id: String,
        chart_id: String,
        chart_revision: u64,
        definition: Box<reports::Definition>,
        #[serde(default = "enabled")]
        enabled: bool,
        #[serde(default)]
        width: ReportSectionWidth,
    },
    /// The person's own question, using the report's filters and its
    /// chosen time range. Each run uses the agent's direct evidence tools.
    Question {
        id: String,
        question: String,
        #[serde(default, skip_serializing_if = "QuestionPeriod::is_report")]
        period: QuestionPeriod,
        // Accept older runtime responses without keeping executable plans.
        #[serde(default, skip_serializing)]
        #[schemars(skip)]
        plan: Option<serde::de::IgnoredAny>,
        #[serde(default, skip_serializing)]
        #[schemars(skip)]
        planned_at: Option<serde::de::IgnoredAny>,
        #[serde(default = "enabled")]
        enabled: bool,
        #[serde(default)]
        width: ReportSectionWidth,
    },
}
