//! Existing report filters and calendar wire vocabulary.
use super::{QuestionPeriod, enabled};
use crate::{
    AppError,
    insights::{analysis, reflection},
};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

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
        #[serde(default = "seven_days")]
        days: u32,
    },
}

const fn previous_month() -> i32 {
    -1
}

const fn seven_days() -> u32 {
    7
}

impl Default for DateRange {
    fn default() -> Self {
        Self::Month {
            month: None,
            offset: -1,
        }
    }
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
        let options = analysis::Options {
            selection: self.selection(period),
            ..analysis::Options::reflection()
        };
        let selection = analysis::validation::selection(&options)?;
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
    pub fn selection(&self, period: &reflection::Period) -> analysis::Selection {
        analysis::Selection {
            start: Some(period.start.clone()),
            end: Some(period.end.clone()),
            projects: self.projects.clone(),
            agents: self.agents.clone(),
            exporters: self.exporters.clone(),
            sources: self.sources.clone(),
            exclude_subagents: self.exclude_subagents,
            topics: self.topics.clone(),
            subjects: self.subjects.clone(),
            ..analysis::Selection::default()
        }
    }
}
