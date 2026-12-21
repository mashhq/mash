use super::{Chat, Limits, Query, QueryScope, Scalar};
use mash_model::AppError;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

const SQL: &str = include_str!("decisions.sql");
const MONTH_MS: i64 = 30 * 24 * 60 * 60 * 1000;

#[derive(Debug, Clone, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct DecisionHistory {
    /// Project key or recorded folder. Give a project or a chat.
    pub project: Option<String>,
    /// Read one chat and its machine.
    pub chat: Option<Chat>,
    /// Limit a project to these authorized machines.
    pub nodes: Option<Vec<String>>,
    /// Optional literal phrase in the decision, subject or rationale.
    pub subject: Option<String>,
    /// Inclusive UTC epoch milliseconds. Defaults to 30 days ago for a project.
    pub after_ms: Option<i64>,
    /// Exclusive UTC epoch milliseconds for cited and recorded evidence.
    pub before_ms: Option<i64>,
}

impl DecisionHistory {
    pub fn query(&self, now: i64) -> Result<Query, AppError> {
        let end = self.before_ms.unwrap_or(now);
        let (nodes, start) = match (&self.chat, &self.project, &self.nodes) {
            (Some(chat), None, None)
                if !chat.chat_id.trim().is_empty() && !chat.node.trim().is_empty() =>
            {
                (Some(vec![chat.node.clone()]), self.after_ms)
            }
            (None, Some(project), nodes) if !project.trim().is_empty() => (
                nodes.clone(),
                self.after_ms.or(Some(end.saturating_sub(MONTH_MS))),
            ),
            _ => {
                return Err(AppError::usage(
                    "Choose a project or one chat and its machine.",
                ));
            }
        };
        let subject = self.subject.as_deref().unwrap_or("").trim();
        if start.is_some_and(|start| start >= end)
            || subject.chars().count() > 160
            || nodes.as_ref().is_some_and(|nodes| {
                nodes.is_empty() || nodes.iter().any(|node| node.trim().is_empty())
            })
        {
            return Err(AppError::usage(
                "Choose a valid time window, machine and subject.",
            ));
        }
        let scope = QueryScope {
            start,
            end: Some(end),
            projects: self.project.clone().map(|project| vec![project]),
            exclude_subagents: self.chat.is_none(),
            ..QueryScope::default()
        };
        scope.validate()?;
        let mut sql = SQL.replace(
            "/* recorded cutoff */",
            if self.before_ms.is_some() {
                "AND recorded_at < to_timestamp($cutoff / 1000.0)"
            } else {
                ""
            },
        );
        let mut parameters = BTreeMap::new();
        let words = (!subject.is_empty()).then(|| subject.to_owned());
        for (marker, column) in [
            (
                "/* saved subject */",
                "r.body || ' ' || coalesce(r.rationale, '')",
            ),
            (
                "/* observed subject */",
                "coalesce(subject, '') || ' ' || statement",
            ),
        ] {
            let mut clause = String::new();
            crate::analytics::evidence::matching(
                &mut clause,
                &mut parameters,
                column,
                words.as_slice(),
            );
            sql = sql.replace(marker, &clause);
        }
        if self.before_ms.is_some() {
            parameters.insert("cutoff".into(), Scalar::Integer(end));
        }
        Ok(Query {
            nodes,
            selection: Some(scope),
            sql,
            parameters,
            limits: Limits {
                max_rows: 12,
                max_bytes: 96_000,
                timeout_ms: 8_000,
            },
        })
    }
}
