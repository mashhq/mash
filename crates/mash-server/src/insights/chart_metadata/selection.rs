use super::{dates::Aware, numbers::Integer};
use mash_protocol::insights::analysis::{ChatRef, TurnRef};
use serde::{Deserialize, Serialize};

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Source {
    id: String,
    node: String,
    revision: Integer,
    record_revision: String,
    schema_version: Integer,
    #[serde(default)]
    coverage: Coverage,
}

#[derive(Default, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
enum Coverage {
    Complete,
    Partial,
    #[default]
    Unknown,
}

#[derive(Default, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(in crate::insights) struct Scope {
    #[serde(default, deserialize_with = "super::objects::optional_many")]
    chats: Option<Vec<ChatRef>>,
    #[serde(default, deserialize_with = "super::objects::optional_many")]
    turns: Option<Vec<TurnRef>>,
    start: Option<Integer>,
    end: Option<Integer>,
    projects: Option<Vec<String>>,
    agents: Option<Vec<String>>,
    exporters: Option<Vec<String>>,
    sources: Option<Vec<String>>,
    #[serde(default)]
    exclude_subagents: bool,
    topics: Option<Vec<String>>,
    subjects: Option<Vec<String>>,
}

impl Scope {
    pub(in crate::insights) fn validate(&self) -> Result<(), ()> {
        if (self.chats.is_some() && self.turns.is_some())
            || matches!((self.start, self.end), (Some(start), Some(end)) if start >= end)
        {
            Err(())
        } else {
            Ok(())
        }
    }
}

#[derive(Default, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(super) struct AnalysisScope {
    #[serde(default, deserialize_with = "super::objects::optional_many")]
    chats: Option<Vec<ChatRef>>,
    #[serde(default, deserialize_with = "super::objects::optional_many")]
    pub(super) turns: Option<Vec<TurnRef>>,
    start: Option<Aware>,
    end: Option<Aware>,
    projects: Option<Vec<String>>,
    agents: Option<Vec<String>>,
    exporters: Option<Vec<String>>,
    sources: Option<Vec<String>>,
    #[serde(default)]
    exclude_subagents: bool,
    topics: Option<Vec<String>>,
    subjects: Option<Vec<String>>,
}

impl AnalysisScope {
    pub(super) fn validate(&self) -> Result<(), ()> {
        if (self.chats.is_some() && self.turns.is_some())
            || matches!((&self.start, &self.end), (Some(start), Some(end)) if start.instant() >= end.instant())
        {
            Err(())
        } else {
            Ok(())
        }
    }
}
