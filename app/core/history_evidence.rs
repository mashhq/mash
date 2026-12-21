//! Bounded historical reads for resuming work and inspecting observed failures.
use crate::analytics::{
    ChatRef, FieldCoverage, Limits, Query, QueryScope, ResultSet, RevisionQuery, Scalar,
};
use crate::{AppError, config::ResolvedConfig};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

use super::evidence::{context::clip, lookups::text};

mod changes;
mod decisions;
pub use changes::{Artifact, Change, Trace};
pub use decisions::{Decision, DecisionHistory};

const RESUME: &str = include_str!("history_evidence/resume.sql");
const NOTES: &str = include_str!("history_evidence/notes.sql");
const FAILURES: &str = include_str!("history_evidence/failures.sql");
const FORTNIGHT_MS: i64 = 14 * 24 * 60 * 60 * 1000;
const MAX_FAILURES: usize = 8;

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

#[derive(Debug, Clone)]
pub enum Request {
    Resume(Resume),
    Failure(Failure),
    Decisions(DecisionHistory),
    Trace(Trace),
}

#[derive(Debug, Serialize)]
#[serde(untagged)]
pub enum Response {
    Resume {
        evidence: Vec<Event>,
        provenance: Provenance,
    },
    Failure {
        failures: Vec<Event>,
        dialogue: Vec<Event>,
        provenance: Provenance,
    },
    Decisions {
        decisions: Vec<Decision>,
        provenance: Provenance,
    },
    Trace {
        anchor: LookupView,
        changes: Vec<Change>,
        provenance: Provenance,
    },
}

#[derive(Debug, Serialize)]
pub struct Provenance {
    scope: QueryScope,
    nodes: Option<Vec<String>>,
    source_revision: String,
    coverage: Vec<FieldCoverage>,
    warnings: Vec<String>,
    truncated: bool,
}

#[derive(Debug, Serialize)]
pub struct Event {
    kind: Kind,
    chat_id: String,
    title: Option<String>,
    agent: Option<String>,
    at: Option<String>,
    role: Option<String>,
    text: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    tool: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    program: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    status: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    exit_status: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    duration_ms: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    call: Option<LookupView>,
    lookup: Lookup,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "snake_case")]
enum Kind {
    Dialogue,
    Handoff,
    Choice,
    Outcome,
    Friction,
    ToolFailure,
}

#[derive(Debug, Serialize)]
struct Lookup {
    view: LookupView,
}

#[derive(Debug, Clone, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct LookupView {
    /// Message ID from lookup.view.
    pub id: String,
    /// Machine ID from lookup.view.
    pub shared: String,
}

fn build(request: Conversation, now: i64) -> Result<Query, AppError> {
    let (sql, nodes, scope, chat_id, tool, annotations, rows) = match request {
        Conversation::Resume(resume) => {
            let end = resume.before_ms.unwrap_or(now);
            let (nodes, chat_id, default_start) = match (resume.chat, &resume.project, resume.nodes)
            {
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

#[cfg(test)]
mod tests;

pub async fn run(configuration: &ResolvedConfig, request: Request) -> Result<Response, AppError> {
    let request = match request {
        Request::Resume(input) => Conversation::Resume(input),
        Request::Failure(input) => Conversation::Failure(input),
        Request::Decisions(input) => return decisions::run(configuration, input).await,
        Request::Trace(input) => return changes::run(configuration, input).await,
    };
    conversation(configuration, request).await
}

enum Conversation {
    Resume(Resume),
    Failure(Failure),
}

async fn conversation(
    configuration: &ResolvedConfig,
    request: Conversation,
) -> Result<Response, AppError> {
    let failure = matches!(request, Conversation::Failure(_));
    let chat = match &request {
        Conversation::Resume(resume) => resume.chat.clone(),
        Conversation::Failure(failure) => Some(failure.chat.clone()),
    };
    let mut query = build(request, jiff::Timestamp::now().as_millisecond())?;
    let server = super::required_shared(configuration)?;
    if let Some(chat) = chat {
        // Bind the physical chat before the analytical views expand their
        // tool and message relations. A WHERE clause on the final result
        // alone can leave those relations reading an entire machine.
        if let Some(scope) = &mut query.selection {
            scope.chats = Some(vec![resolve_chat(server, chat).await?]);
        }
    }
    let mut result = crate::shared::client::analytics::query(server, &query).await?;
    let output = configuration.redaction.output();
    let evidence = events(&result, output)?;
    let response = if failure {
        let (mut failures, dialogue): (Vec<_>, Vec<_>) = evidence
            .into_iter()
            .partition(|event| matches!(event.kind, Kind::ToolFailure));
        result.truncated |= failures.len() > MAX_FAILURES;
        failures.truncate(MAX_FAILURES);
        Response::Failure {
            failures,
            dialogue,
            provenance: provenance(query, result),
        }
    } else {
        Response::Resume {
            evidence,
            provenance: provenance(query, result),
        }
    };
    Ok(response)
}

async fn resolve_chat(
    server: &crate::config::SharedConfig,
    chat: Chat,
) -> Result<ChatRef, AppError> {
    let revision = crate::shared::client::analytics::revision(
        server,
        &RevisionQuery {
            nodes: Some(vec![chat.node.clone()]),
        },
    )
    .await?;
    let source = revision
        .sources
        .into_iter()
        .find(|source| source.node == chat.node)
        .ok_or_else(|| {
            AppError::not_found("the chat's machine is outside the available history")
        })?;
    Ok(ChatRef {
        source_id: source.id,
        chat_id: chat.chat_id,
    })
}

fn provenance(query: Query, mut result: ResultSet) -> Provenance {
    result.warnings.sort();
    result.warnings.dedup();
    Provenance {
        scope: query.selection.unwrap_or_default(),
        nodes: query.nodes,
        source_revision: result.provenance.source_revision,
        coverage: result.provenance.coverage,
        warnings: result.warnings,
        truncated: result.truncated,
    }
}

fn events(result: &ResultSet, output: crate::redaction::Policy) -> Result<Vec<Event>, AppError> {
    result
        .rows
        .iter()
        .map(|row| {
            let field = |name| text(result, row, name);
            let invalid = || AppError::internal("history evidence row lacks its citation or kind");
            let kind = match field("kind").as_deref() {
                Some("dialogue") => Kind::Dialogue,
                Some("handoff") => Kind::Handoff,
                Some("choice") => Kind::Choice,
                Some("outcome") => Kind::Outcome,
                Some("friction") => Kind::Friction,
                Some("tool_failure") => Kind::ToolFailure,
                _ => return Err(invalid()),
            };
            let snippet = if matches!(kind, Kind::Handoff) {
                1800
            } else {
                650
            };
            let shown = |name| field(name).map(|value| clip(&output.text(&value), snippet));
            let node = field("node").ok_or_else(invalid)?;
            let opened = |id| LookupView {
                id,
                shared: node.clone(),
            };
            Ok(Event {
                kind,
                chat_id: field("chat_id").ok_or_else(invalid)?,
                title: shown("title"),
                agent: shown("agent"),
                at: field("at"),
                role: field("role"),
                text: shown("text").unwrap_or_default(),
                tool: shown("tool"),
                program: shown("program"),
                status: shown("status"),
                exit_status: field("exit_status").and_then(|code| code.parse().ok()),
                duration_ms: field("duration_ms").and_then(|value| value.parse().ok()),
                call: field("call_message_id").map(opened),
                lookup: Lookup {
                    view: opened(field("message_id").ok_or_else(invalid)?),
                },
            })
        })
        .collect()
}
