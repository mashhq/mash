//! Typed pushdown for Themes. Metadata remains available for identity validation.
use crate::AppError;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Default, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct Selection {
    /// Omit for complete canonical messages; Themes requests a dialogue projection.
    pub text: Option<Text>,
    pub chats: Option<Vec<ChatRef>>,
    pub turns: Option<Vec<TurnRef>>,
    /// Inclusive UTC epoch milliseconds. Unknown dates remain for exclusion counts.
    pub start: Option<i64>,
    /// Exclusive UTC epoch milliseconds.
    pub end: Option<i64>,
    pub projects: Option<Vec<String>>,
    pub agents: Option<Vec<crate::provider::Provider>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub exporters: Option<Vec<String>>,
    pub sources: Option<Vec<String>>,
    pub exclude_subagents: bool,
    /// Chats under any of these topics (`topics.topic_id`, at any level).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub topics: Option<Vec<String>>,
    /// Chats whose choices name any of these subjects (`subjects.subject_id`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub subjects: Option<Vec<String>>,
}

#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Text {
    #[default]
    User,
    Dialogue,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ChatRef {
    pub source_id: String,
    pub chat_id: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct TurnRef {
    pub source_id: String,
    pub chat_id: String,
    pub turn_id: String,
}

impl Selection {
    pub fn scope(&self) -> QueryScope {
        QueryScope {
            chats: self.chats.clone(),
            turns: self.turns.clone(),
            start: self.start,
            end: self.end,
            projects: self.projects.clone(),
            agents: self.agents.clone(),
            exporters: self.exporters.clone(),
            sources: self.sources.clone(),
            exclude_subagents: self.exclude_subagents,
            topics: self.topics.clone(),
            subjects: self.subjects.clone(),
        }
    }

    pub fn validate(&self) -> Result<(), AppError> {
        if self.exporters.as_ref().is_some_and(|values| {
            values.len() > 128
                || values
                    .iter()
                    .any(|name| !mash_model::provider::valid_exporter(name))
        }) {
            return Err(AppError::usage("invalid custom exporter selection"));
        }
        for (ids, what) in [(&self.topics, "topics"), (&self.subjects, "subjects")] {
            if ids.as_ref().is_some_and(|ids| {
                ids.is_empty()
                    || ids.len() > 256
                    || ids
                        .iter()
                        .any(|id| id.len() != 16 || !id.bytes().all(|b| b.is_ascii_hexdigit()))
            }) {
                return Err(AppError::usage(format!(
                    "choose between 1 and 256 {what}, by their ID"
                )));
            }
        }
        if self.chats.is_some() && self.turns.is_some() {
            return Err(AppError::usage("select chats or turns, not both"));
        }
        if self
            .start
            .zip(self.end)
            .is_some_and(|(start, end)| start >= end)
        {
            return Err(AppError::usage("analysis start must precede its end"));
        }
        let encoded = serde_json::to_vec(self)
            .map_err(|error| AppError::usage(format!("invalid analysis selection: {error}")))?;
        if encoded.len() > 60 * 1024 {
            return Err(AppError::usage("analysis selection exceeds 60 KiB"));
        }
        Ok(())
    }
}

#[expect(
    clippy::trivially_copy_pass_by_ref,
    reason = "Serde skip predicates receive references"
)]
pub(super) fn is_zero(value: &u64) -> bool {
    *value == 0
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct QueryScope {
    pub chats: Option<Vec<ChatRef>>,
    pub turns: Option<Vec<TurnRef>>,
    /// Inclusive UTC epoch milliseconds. Undated messages are excluded when bounded.
    pub start: Option<i64>,
    /// Exclusive UTC epoch milliseconds.
    pub end: Option<i64>,
    pub projects: Option<Vec<String>>,
    pub agents: Option<Vec<crate::provider::Provider>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub exporters: Option<Vec<String>>,
    pub sources: Option<Vec<String>>,
    pub exclude_subagents: bool,
    /// Chats under any of these topics (`topics.topic_id`, at any level).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub topics: Option<Vec<String>>,
    /// Chats whose choices name any of these subjects (`subjects.subject_id`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub subjects: Option<Vec<String>>,
}

impl QueryScope {
    /// Reconstruct the same selectors without imposing a text projection.
    pub fn selection(&self) -> Selection {
        Selection {
            chats: self.chats.clone(),
            turns: self.turns.clone(),
            start: self.start,
            end: self.end,
            projects: self.projects.clone(),
            agents: self.agents.clone(),
            exporters: self.exporters.clone(),
            sources: self.sources.clone(),
            exclude_subagents: self.exclude_subagents,
            topics: self.topics.clone(),
            subjects: self.subjects.clone(),
            ..Selection::default()
        }
    }

    pub fn validate(&self) -> Result<(), AppError> {
        self.selection().validate()
    }
}
