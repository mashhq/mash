//! Full report definitions, kept by the same runtime as their derived results.
use super::{reflection, reports, runtime, types::ProcessRequest};
use crate::{AppError, config::ResolvedConfig};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Deserialize, Serialize, JsonSchema)]
#[serde(tag = "action", rename_all = "snake_case", deny_unknown_fields)]
#[schemars(rename = "DocumentAction")]
pub enum Action {
    List,
    Get {
        id: String,
    },
    Prepare {
        id: String,
        expected_revision: u64,
    },
    Month {
        preset: MonthPreset,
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
}

impl Action {
    pub fn writes(&self) -> bool {
        !matches!(
            self,
            Self::List | Self::Get { .. } | Self::Prepare { .. } | Self::Month { .. }
        )
    }
}

#[derive(Debug, Clone, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(rename = "ReportScope")]
pub struct Scope {
    pub nodes: Option<Vec<String>>,
    pub projects: Option<Vec<String>>,
    pub agents: Option<Vec<crate::provider::Provider>>,
    pub exporters: Option<Vec<String>>,
    pub sources: Option<Vec<String>>,
    #[serde(default = "enabled")]
    pub exclude_subagents: bool,
    /// Chats under any of these topics, by `topics.topic_id` at any level.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub topics: Option<Vec<String>>,
    /// Chats whose choices name any of these subjects, by `subjects.subject_id`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub subjects: Option<Vec<String>>,
}

impl Default for Scope {
    fn default() -> Self {
        Self {
            nodes: None,
            projects: None,
            agents: None,
            exporters: None,
            sources: None,
            exclude_subagents: true,
            topics: None,
            subjects: None,
        }
    }
}

#[derive(Debug, Clone, Deserialize, Serialize, JsonSchema)]
#[serde(tag = "mode", rename_all = "snake_case", deny_unknown_fields)]
#[schemars(rename = "ReportDateRange")]
pub enum DateRange {
    Month {
        /// A first-of-month date, or null for a relative calendar month.
        month: Option<String>,
        #[serde(default = "previous_month")]
        offset: i32,
    },
    Fixed {
        start: String,
        through: String,
    },
    Rolling {
        days: u32,
    },
}

const fn previous_month() -> i32 {
    -1
}
const fn enabled() -> bool {
    true
}

impl Default for DateRange {
    fn default() -> Self {
        Self::Month {
            month: None,
            offset: -1,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ReportSectionKind {
    Summary,
    Numbers,
    Activity,
    ChatMap,
    Topics,
    Priorities,
    Observations,
    Projects,
    Friction,
    Automations,
    Questions,
    TimePattern,
    Memories,
    LeanedOn,
}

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

#[derive(Debug, Clone, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(rename = "DocumentDefinition")]
pub struct Definition {
    pub name: String,
    #[serde(default)]
    pub scope: Scope,
    #[serde(default)]
    pub period: DateRange,
    pub time_zone: String,
    pub sections: Vec<ReportSection>,
}

#[derive(Debug, Clone, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SavedDocument {
    pub format_version: u32,
    pub id: String,
    pub revision: u64,
    pub created_at: String,
    pub updated_at: String,
    pub definition: Definition,
}

#[derive(Debug, Clone, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Documents {
    pub reports: Vec<SavedDocument>,
    pub prepared: Option<PreparedDocument>,
}

#[derive(Debug, Clone, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct PreparedDocument {
    pub report: SavedDocument,
    pub period: reflection::Period,
    pub scope_key: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub preset: Option<MonthPreset>,
}

#[derive(Debug, Clone, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(rename = "ReportMonthPreset")]
pub struct MonthPreset {
    pub month: String,
    pub time_zone: String,
}

pub(super) async fn run(
    configuration: &ResolvedConfig,
    request: Action,
) -> Result<Documents, AppError> {
    runtime::invoke(
        configuration,
        ProcessRequest::Document {
            request,
            question_periods: true,
        },
        30_000,
    )
    .await
}

impl Scope {
    /// Only a question can remove the report's date bounds. All other
    /// filters still apply, and its own plan may narrow the dates again.
    pub fn question_scope(
        &self,
        period: &reflection::Period,
        question_period: QuestionPeriod,
    ) -> Result<crate::analytics::QueryScope, AppError> {
        let mut scope = self.query_scope(period)?;
        if question_period == QuestionPeriod::AllHistory {
            scope.start = None;
            scope.end = None;
        }
        Ok(scope)
    }

    /// Memory has its own saved/changed dates in the query. A dialogue date
    /// filter would hide records whose saving chat was quiet in this period.
    pub fn memory_scope(
        &self,
        period: &reflection::Period,
    ) -> Result<Option<crate::analytics::QueryScope>, AppError> {
        let mut selection = self.query_scope(period)?;
        if self.projects.is_none()
            && self.agents.is_none()
            && self.exporters.is_none()
            && self.sources.is_none()
            && self.topics.is_none()
            && self.subjects.is_none()
        {
            return Ok(None);
        }
        selection.start = None;
        selection.end = None;
        Ok(Some(selection))
    }

    pub fn validate(&self) -> Result<(), AppError> {
        for values in [
            &self.nodes,
            &self.projects,
            &self.exporters,
            &self.sources,
            &self.topics,
            &self.subjects,
        ]
        .into_iter()
        .flatten()
        {
            if values.is_empty()
                || values.len() > 1000
                || values.iter().any(|value| value.trim().is_empty())
            {
                return Err(AppError::usage(
                    "report filters require between one and 1000 nonblank identifiers",
                ));
            }
        }
        if self
            .agents
            .as_ref()
            .is_some_and(|values| values.is_empty() || values.len() > 1000)
        {
            return Err(AppError::usage(
                "choose at least one agent or omit the agent filter",
            ));
        }
        Ok(())
    }

    pub fn query_scope(
        &self,
        period: &reflection::Period,
    ) -> Result<crate::analytics::QueryScope, AppError> {
        self.validate()?;
        let options = super::analysis::Options {
            selection: self.selection(period),
            ..super::analysis::Options::reflection()
        };
        let selection = super::analysis::selection(&options)?;
        Ok(crate::analytics::QueryScope {
            start: selection.start,
            end: selection.end,
            projects: selection.projects,
            agents: selection.agents,
            exporters: selection.exporters,
            sources: selection.sources,
            exclude_subagents: selection.exclude_subagents,
            topics: selection.topics,
            subjects: selection.subjects,
            ..crate::analytics::QueryScope::default()
        })
    }

    /// The same selection feeds all report sections; nodes travel separately.
    pub fn selection(&self, period: &reflection::Period) -> super::analysis::Selection {
        super::analysis::Selection {
            start: Some(period.start.clone()),
            end: Some(period.end.clone()),
            projects: self.projects.clone(),
            agents: self.agents.clone(),
            exporters: self.exporters.clone(),
            sources: self.sources.clone(),
            exclude_subagents: self.exclude_subagents,
            topics: self.topics.clone(),
            subjects: self.subjects.clone(),
            ..super::analysis::Selection::default()
        }
    }
}

#[cfg(test)]
#[path = "documents/retired_tests.rs"]
mod retired_tests;

#[cfg(test)]
mod tests {
    use super::*;

    fn period() -> reflection::Period {
        reflection::Period {
            start: "2026-11-01T00:00:00-04:00".into(),
            end: "2026-12-01T00:00:00-05:00".into(),
            time_zone: "America/New_York".into(),
        }
    }

    #[test]
    fn report_scope_keeps_every_filter_at_the_query_boundary() {
        let scope: Scope = serde_json::from_value(serde_json::json!({
            "nodes": ["daikon"], "projects": ["mash"], "agents": ["codex"],
            "exporters": ["hermes-engineer"], "sources": ["source-a"],
        }))
        .unwrap();
        let query = serde_json::to_value(scope.query_scope(&period()).unwrap()).unwrap();
        assert_eq!(query["projects"], serde_json::json!(["mash"]));
        assert_eq!(query["agents"], serde_json::json!(["codex"]));
        assert_eq!(query["exporters"], serde_json::json!(["hermes-engineer"]));
        assert_eq!(query["sources"], serde_json::json!(["source-a"]));
        assert_eq!(query["exclude_subagents"], true);
        assert_eq!(query["start"], 1_793_505_600_000_i64);
        assert_eq!(query["end"], 1_796_101_200_000_i64);
        assert_eq!(scope.nodes, Some(vec!["daikon".to_owned()]));
    }

    #[test]
    fn default_report_memory_does_not_require_a_saving_chat_in_the_period() {
        let scope = Scope {
            nodes: Some(vec!["daikon".into()]),
            ..Scope::default()
        };
        assert!(scope.memory_scope(&period()).unwrap().is_none());
    }

    #[test]
    fn empty_report_filters_are_not_all_history() {
        for field in ["nodes", "projects", "agents", "exporters", "sources"] {
            let scope: Scope = serde_json::from_value(serde_json::json!({field: []})).unwrap();
            assert!(scope.query_scope(&period()).is_err(), "{field}");
        }
    }
}
