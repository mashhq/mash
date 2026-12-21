//! Bounded evidence query plans shared by Mash MCP and the dashboard assistant.
use super::{Limits, Query, QueryScope, Scalar};
use mash_model::AppError;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

mod changes;
mod decisions;
pub use changes::{Artifact, Trace};
pub use decisions::DecisionHistory;

const RESUME: &str = include_str!("history_evidence/resume.sql");
const NOTES: &str = include_str!("history_evidence/notes.sql");
const FAILURES: &str = include_str!("history_evidence/failures.sql");
const FORTNIGHT_MS: i64 = 14 * 24 * 60 * 60 * 1000;

#[derive(Debug, Clone, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Resume {
    /// Project key or recorded project folder. Use a project or a chat.
    pub project: Option<String>,
    /// Read one chat instead of selecting the most recent chats in a project.
    pub chat: Option<Chat>,
    /// Limit a project to these machines.
    pub nodes: Option<Vec<String>>,
    /// Inclusive UTC epoch milliseconds. Defaults to 14 days ago for a project.
    pub after_ms: Option<i64>,
    /// Exclusive UTC epoch milliseconds. Set to a past time for a replay.
    pub before_ms: Option<i64>,
}

#[derive(Debug, Clone, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Chat {
    pub chat_id: String,
    /// Machine ID from a Mash search, list-chats result or view lookup.
    pub node: String,
}

#[derive(Debug, Clone, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Failure {
    pub chat: Chat,
    /// Exact recorded tool or shell program name, case insensitive.
    pub tool: Option<String>,
    /// Inclusive UTC epoch milliseconds.
    pub after_ms: Option<i64>,
    /// Exclusive UTC epoch milliseconds.
    pub before_ms: Option<i64>,
}

#[derive(Debug, Clone, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct LookupView {
    /// Message ID from lookup.view.
    pub id: String,
    /// Machine ID from lookup.view.
    pub shared: String,
}

pub enum Conversation {
    Resume(Resume),
    Failure(Failure),
}

impl Conversation {
    pub fn query(self, now: i64, include_failure_output: bool) -> Result<Query, AppError> {
        let (sql, nodes, scope, chat_id, tool, annotations, rows) = match self {
            Conversation::Resume(resume) => {
                let end = resume.before_ms.unwrap_or(now);
                let (nodes, chat_id, default_start) =
                    match (resume.chat, &resume.project, resume.nodes) {
                        (Some(chat), None, None) => (Some(vec![chat.node]), chat.chat_id, None),
                        (None, Some(project), nodes) if !project.trim().is_empty() => {
                            (nodes, String::new(), Some(end.saturating_sub(FORTNIGHT_MS)))
                        }
                        _ => {
                            return Err(AppError::usage(
                                "Choose a project or one chat and its machine.",
                            ));
                        }
                    };
                let scope = QueryScope {
                    start: resume.after_ms.or(default_start),
                    end: Some(end),
                    projects: resume.project.map(|project| vec![project]),
                    exclude_subagents: chat_id.is_empty(),
                    ..QueryScope::default()
                };
                (
                    RESUME,
                    nodes,
                    scope,
                    chat_id,
                    String::new(),
                    resume.before_ms.is_none(),
                    29,
                )
            }
            Conversation::Failure(failure) => {
                let scope = QueryScope {
                    start: failure.after_ms,
                    end: failure.before_ms,
                    ..QueryScope::default()
                };
                (
                    FAILURES,
                    Some(vec![failure.chat.node]),
                    scope,
                    failure.chat.chat_id,
                    failure.tool.unwrap_or_default().trim().to_lowercase(),
                    false,
                    17,
                )
            }
        };
        scope.validate()?;
        if scope
            .start
            .zip(scope.end)
            .is_some_and(|(start, end)| start >= end)
            || nodes.as_ref().is_some_and(|nodes| {
                nodes.is_empty() || nodes.iter().any(|node| node.trim().is_empty())
            })
            || (scope.projects.is_none() && chat_id.trim().is_empty())
            || chat_id.len() > 4096
            || tool.len() > 256
        {
            return Err(AppError::usage(
                "Choose a valid time window, machine, chat and tool.",
            ));
        }
        let mut parameters = BTreeMap::from([("chat".into(), Scalar::Text(chat_id))]);
        if sql == FAILURES {
            parameters.insert("tool".into(), Scalar::Text(tool));
            parameters.insert(
                "include_output".into(),
                Scalar::Boolean(include_failure_output),
            );
        }
        let sql = sql.replace(
            "/* recent annotations */",
            if annotations { NOTES } else { "" },
        );
        Ok(Query {
            nodes,
            selection: Some(scope),
            sql,
            parameters,
            limits: Limits {
                max_rows: rows,
                max_bytes: 256_000,
                timeout_ms: 8_000,
            },
        })
    }
}
