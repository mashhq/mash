use super::{Chat, Limits, Lookup, LookupView, Query, QueryScope, Response, Scalar};
use super::{clip, provenance, resolve_chat, text};
use crate::{AppError, config::ResolvedConfig};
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

#[derive(Debug, Serialize)]
pub struct Decision {
    basis: Basis,
    statement: String,
    rationale: Option<String>,
    quote: Option<String>,
    subject: Option<String>,
    decided_by: Option<String>,
    state: Option<String>,
    review: Option<String>,
    conflicted: Option<bool>,
    effective_at: Option<String>,
    ended_at: Option<String>,
    recorded_at: String,
    cited_at: String,
    record_id: Option<String>,
    chat_id: String,
    lookup: Lookup,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "snake_case")]
enum Basis {
    SavedDecision,
    RecordedChoice,
}

impl DecisionHistory {
    fn query(&self, now: i64) -> Result<Query, AppError> {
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

pub(super) async fn run(
    configuration: &ResolvedConfig,
    input: DecisionHistory,
) -> Result<Response, AppError> {
    let mut query = input.query(jiff::Timestamp::now().as_millisecond())?;
    let server = super::super::required_shared(configuration)?;
    if let Some(chat) = input.chat {
        let exact = resolve_chat(server, chat).await?;
        if let Some(scope) = &mut query.selection {
            scope.chats = Some(vec![exact]);
        }
    }
    let result = crate::shared::client::analytics::query(server, &query).await?;
    let policy = configuration.redaction.output();
    let decisions = result
        .rows
        .iter()
        .map(|row| {
            let raw = |name| text(&result, row, name);
            let malformed = || AppError::internal("decision history row lacks evidence");
            let field = |name| raw(name).ok_or_else(malformed);
            let shown = |name| raw(name).map(|value| clip(&policy.text(&value), 850));
            Ok(Decision {
                basis: if raw("record_id").is_some() {
                    Basis::SavedDecision
                } else {
                    Basis::RecordedChoice
                },
                statement: shown("statement").ok_or_else(malformed)?,
                rationale: shown("rationale"),
                quote: shown("quote"),
                subject: shown("subject"),
                decided_by: shown("decided_by"),
                state: shown("state"),
                review: shown("review"),
                conflicted: raw("conflicted").and_then(|value| value.parse().ok()),
                effective_at: raw("effective_at"),
                ended_at: raw("ended_at"),
                recorded_at: field("recorded_at")?,
                cited_at: field("cited_at")?,
                record_id: raw("record_id"),
                chat_id: field("chat_id")?,
                lookup: Lookup {
                    view: LookupView {
                        id: field("message_id")?,
                        shared: field("node")?,
                    },
                },
            })
        })
        .collect::<Result<_, AppError>>()?;
    Ok(Response::Decisions {
        decisions,
        provenance: provenance(query, result),
    })
}

#[cfg(test)]
pub(super) fn statement() -> Query {
    DecisionHistory {
        project: Some("example/repo".into()),
        chat: None,
        nodes: None,
        subject: Some("selected approach".into()),
        after_ms: None,
        before_ms: Some(50_000),
    }
    .query(50_001)
    .unwrap()
}
