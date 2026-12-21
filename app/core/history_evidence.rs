//! Bounded historical reads for resuming work and inspecting observed failures.
use crate::analytics::history_evidence::Conversation;
pub use crate::analytics::project_tools;
use crate::analytics::{ChatRef, FieldCoverage, Query, QueryScope, ResultSet, RevisionQuery};
use crate::{AppError, config::ResolvedConfig};
use serde::Serialize;

use super::evidence::{context::clip, lookups::text};

mod changes;
mod decisions;
pub use crate::analytics::history_evidence::{
    Artifact, Chat, DecisionHistory, Failure, LookupView, Resume, Trace,
};
pub use changes::Change;
pub use decisions::Decision;

const MAX_FAILURES: usize = 8;

#[derive(Debug, Clone)]
pub enum Request {
    Resume(Resume),
    Failure(Failure),
    Decisions(DecisionHistory),
    Trace(Trace),
    Project(project_tools::Request),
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
    Project(project_tools::Report),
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

#[cfg(test)]
mod tests;

pub async fn run(configuration: &ResolvedConfig, request: Request) -> Result<Response, AppError> {
    let request = match request {
        Request::Resume(input) => Conversation::Resume(input),
        Request::Failure(input) => Conversation::Failure(input),
        Request::Decisions(input) => return decisions::run(configuration, input).await,
        Request::Trace(input) => return changes::run(configuration, input).await,
        Request::Project(request) => {
            let plan = request.plan(jiff::Timestamp::now().as_millisecond())?;
            let server = super::required_shared(configuration)?;
            let result = crate::shared::client::analytics::query(server, &plan.query).await?;
            return Ok(Response::Project(
                plan.report(result, configuration.redaction.output()),
            ));
        }
    };
    conversation(configuration, request).await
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
    let mut query = request.query(jiff::Timestamp::now().as_millisecond(), true)?;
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
