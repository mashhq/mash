use super::{Chat, Limits, LookupView, Query, QueryScope, Scalar};
use mash_model::{
    AppError,
    references::{Filter, Kind},
};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

const SQL: &str = include_str!("changes.sql");
const MONTH_MS: i64 = 30 * 24 * 60 * 60 * 1000;

#[derive(Debug, Clone, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Trace {
    /// Copy lookup.view from a decision or another message.
    pub anchor: LookupView,
    /// Search this project across authorized machines for the given artifact.
    /// Without a project, read only the anchor's chat.
    pub project: Option<String>,
    /// A specific file, issue, pull request or commit. Required with a project.
    pub artifact: Option<Artifact>,
    /// Exclusive UTC epoch milliseconds. A project defaults to 30 days after the anchor.
    pub before_ms: Option<i64>,
}

#[derive(Debug, Clone, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Artifact {
    pub kind: Kind,
    /// Relative file path, GitHub URL or owner/repo#number, or 7–40 character commit SHA.
    pub key: String,
}

impl Trace {
    pub fn artifact_filter(&self) -> Result<Option<Filter>, AppError> {
        if self.anchor.id.trim().is_empty()
            || self.anchor.shared.trim().is_empty()
            || self.anchor.id.len() > 4096
            || self
                .project
                .as_ref()
                .is_some_and(|p| p.trim().is_empty() || self.artifact.is_none())
        {
            return Err(AppError::usage(
                "Choose a message and its machine, and name an artifact for a project-wide trace.",
            ));
        }
        self.artifact
            .as_ref()
            .map(|artifact| Filter::new(artifact.kind, &artifact.key))
            .transpose()
    }

    pub fn query(
        &self,
        chat: &Chat,
        at: Option<i64>,
        filter: Option<Filter>,
    ) -> Result<Query, AppError> {
        let project = self.project.is_some();
        if self.before_ms.is_some() && at.is_none() {
            return Err(AppError::usage(
                "Choose a dated message when setting a time cutoff.",
            ));
        }
        let end = if project {
            let at = at.ok_or_else(|| {
                AppError::usage("Choose a dated message for a project-wide trace.")
            })?;
            Some(self.before_ms.unwrap_or(at.saturating_add(MONTH_MS)))
        } else {
            self.before_ms
        };
        if at.zip(end).is_some_and(|(at, end)| at >= end) {
            return Err(AppError::usage(
                "The end of the trace must be after the anchor.",
            ));
        }
        let scope = QueryScope {
            projects: self.project.clone().map(|p| vec![p]),
            start: at.filter(|_| project),
            end,
            ..QueryScope::default()
        };
        scope.validate()?;
        let parameters = BTreeMap::from([
            ("node".into(), Scalar::Text(chat.node.clone())),
            ("chat".into(), Scalar::Text(chat.chat_id.clone())),
            ("anchor".into(), Scalar::Text(self.anchor.id.clone())),
            ("project".into(), Scalar::Boolean(project)),
            ("anchor_ms".into(), Scalar::Integer(at.unwrap_or_default())),
            (
                "kind".into(),
                Scalar::Text(filter.as_ref().map_or("", |f| f.kind.as_str()).into()),
            ),
            (
                "key".into(),
                Scalar::Text(filter.map_or_else(String::new, |f| f.key)),
            ),
        ]);
        Ok(Query {
            nodes: (!project).then(|| vec![chat.node.clone()]),
            selection: Some(scope),
            sql: SQL.to_owned(),
            parameters,
            limits: Limits {
                max_rows: 24,
                max_bytes: 64_000,
                timeout_ms: 8_000,
            },
        })
    }
}
