//! Mashy presents a bounded, masked subset of the shared history evidence.
use super::{
    Context, Reader, definitions::tool, evidence::text, line, lookup_error, parse, read_error,
};
use mash_llm::Tool;
use mash_model::{redaction::Policy, references::Kind};
use mash_protocol::{
    analytics::{
        ChatRef, Query, ResultSet, RevisionQuery, Scalar,
        history_evidence::{
            Artifact, Chat, Conversation, DecisionHistory, Failure, LookupView, Resume, Trace,
        },
    },
    shared::protocol::View,
};
use mash_storage::storage::MessageContent;
use serde::Deserialize;
use serde_json::json;
use std::fmt::Write as _;

pub(super) fn tools() -> [Tool; 4] {
    let scope = json!({
        "type":"object",
        "properties":{
            "project":{"type":"string","description":"The project key or recorded folder."},
            "chat_id":{"type":"string","description":"A chat_id shown by a lookup or the chat already open."},
            "from":{"type":"string","description":"First day, YYYY-MM-DD."},
            "to":{"type":"string","description":"Last day, included, YYYY-MM-DD."}
        },
        "additionalProperties":false
    });
    [
        tool(
            "resume_context",
            "Recover where work stopped. Give a project or a chat_id. Returns dialogue, handoffs and recorded choices or outcomes with cited message IDs.",
            &scope["properties"],
            &[],
        ),
        tool(
            "explain_failure",
            "Find recorded tool failures in one known chat, with tools, statuses, exit codes, dialogue and message citations.",
            &json!({
                "chat_id":{"type":"string","description":"A chat_id shown by a lookup or the chat already open."},
                "tool":{"type":"string","description":"Optional exact tool or program name."},
                "from":{"type":"string","description":"First day, YYYY-MM-DD."},
                "to":{"type":"string","description":"Last day, included, YYYY-MM-DD."}
            }),
            &["chat_id"],
        ),
        tool(
            "decision_history",
            "Find saved decisions, recorded rationale and cited choices. Choose a project or a chat in scope.",
            &json!({"scope":scope, "subject":{"type":"string","description":"An optional literal phrase in the decision, subject or reason."}}),
            &["scope"],
        ),
        tool(
            "trace_change",
            "Follow recorded file, commit, issue and PR references after a message already shown. Supply a project and one artifact to follow it across chats. A mention alone is only evidence that it was mentioned.",
            &json!({
                "message_id":{"type":"string","description":"A message_id from an earlier lookup."},
                "project":{"type":"string","description":"The anchor's project for a trace across chats."},
                "kind":{"type":"string","enum":["file","commit","issue","pull_request"]},
                "key":{"type":"string","description":"The relative file path, commit SHA, or issue or PR URL. Give kind and key together."},
                "to":{"type":"string","description":"Last day, included, YYYY-MM-DD."}
            }),
            &["message_id"],
        ),
    ]
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ScopeInput {
    project: Option<String>,
    chat_id: Option<String>,
    from: Option<String>,
    to: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct DecisionInput {
    scope: ScopeInput,
    subject: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct FailureInput {
    chat_id: String,
    tool: Option<String>,
    from: Option<String>,
    to: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct TraceInput {
    message_id: String,
    project: Option<String>,
    kind: Option<Kind>,
    key: Option<String>,
    to: Option<String>,
}

fn known_chat(reader: &Reader, id: String) -> Result<Chat, String> {
    let node = reader
        .chat_owner(&id)
        .ok_or_else(|| "Find that chat with chats or search first.".to_owned())?;
    Ok(Chat {
        chat_id: id,
        node: node.to_owned(),
    })
}

fn times(
    reader: &Reader,
    from: Option<&str>,
    to: Option<&str>,
) -> Result<(Option<i64>, Option<i64>), String> {
    let period = reader.period(from, to)?;
    Ok((
        period.after.map(|t| t * 1000),
        period.before.map(|t| t * 1000),
    ))
}

pub(super) async fn run(
    context: &Context,
    reader: &mut Reader,
    name: &str,
    arguments: &str,
) -> Result<String, String> {
    let now = jiff::Timestamp::now().as_millisecond();
    let (query, exact) = match name {
        "resume_context" => {
            let input: ScopeInput = parse(arguments)?;
            let chat = input.chat_id.map(|id| known_chat(reader, id)).transpose()?;
            let (after_ms, before_ms) = times(reader, input.from.as_deref(), input.to.as_deref())?;
            let request = Conversation::Resume(Resume {
                project: input.project,
                chat: chat.clone(),
                nodes: None,
                after_ms,
                before_ms,
            });
            (request.query(now, false).map_err(lookup_error)?, chat)
        }
        "explain_failure" => {
            let input: FailureInput = parse(arguments)?;
            let chat = known_chat(reader, input.chat_id)?;
            let (after_ms, before_ms) = times(reader, input.from.as_deref(), input.to.as_deref())?;
            let request = Conversation::Failure(Failure {
                chat: chat.clone(),
                tool: input.tool,
                after_ms,
                before_ms,
            });
            (request.query(now, false).map_err(lookup_error)?, Some(chat))
        }
        "decision_history" => {
            let DecisionInput {
                scope: input,
                subject,
            } = parse(arguments)?;
            let chat = input.chat_id.map(|id| known_chat(reader, id)).transpose()?;
            let (after_ms, before_ms) = times(reader, input.from.as_deref(), input.to.as_deref())?;
            let request = DecisionHistory {
                project: input.project,
                chat: chat.clone(),
                nodes: None,
                subject,
                after_ms,
                before_ms,
            };
            (request.query(now).map_err(lookup_error)?, chat)
        }
        "trace_change" => trace(context, reader, parse(arguments)?).await?,
        _ => return Err("There is no such lookup.".into()),
    };
    let result = read(context, query, exact).await?;
    if name == "trace_change"
        && result
            .rows
            .first()
            .is_some_and(|row| text(&result, row, "kind").is_none())
    {
        return Err(
            "The cited message is outside the selected history or changed during the trace.".into(),
        );
    }
    Ok(show(reader, &result, name))
}

async fn trace(
    context: &Context,
    reader: &Reader,
    input: TraceInput,
) -> Result<(Query, Option<Chat>), String> {
    let node = reader
        .message_owner(&input.message_id)
        .ok_or_else(|| "Find that message with a lookup first.".to_owned())?;
    let artifact = match (input.kind, input.key) {
        (Some(kind), Some(key)) => Some(Artifact { kind, key }),
        (None, None) => None,
        _ => return Err("Give both the artifact kind and key.".into()),
    };
    let request = Trace {
        anchor: LookupView {
            id: input.message_id,
            shared: node.to_owned(),
        },
        project: input.project,
        artifact,
        before_ms: times(reader, None, input.to.as_deref())?.1,
    };
    let filter = request.artifact_filter().map_err(lookup_error)?;
    let window = context
        .app
        .store
        .view(
            &context.identity,
            View {
                node_id: request.anchor.shared.clone(),
                id: request.anchor.id.clone(),
                context: 0,
                content: MessageContent::SearchProjection,
            },
        )
        .await
        .map_err(lookup_error)?;
    let message = window
        .messages
        .iter()
        .find(|m| m.id == request.anchor.id)
        .ok_or_else(|| "This message is no longer available.".to_owned())?;
    let chat = Chat {
        chat_id: window
            .chat
            .ok_or_else(|| "This message has no available chat.".to_owned())?
            .chat_id,
        node: node.to_owned(),
    };
    let query = request
        .query(&chat, message.created_at, filter)
        .map_err(lookup_error)?;
    Ok((query, request.project.is_none().then_some(chat)))
}

async fn read(
    context: &Context,
    mut query: Query,
    exact: Option<Chat>,
) -> Result<ResultSet, String> {
    if let Some(chat) = exact {
        let revision = context
            .app
            .store
            .history()
            .analytics_revision(
                &context.identity,
                &crate::analytics::nodes(&context.app, &context.identity),
                &RevisionQuery {
                    nodes: Some(vec![chat.node.clone()]),
                },
            )
            .await
            .map_err(lookup_error)?;
        let source = revision
            .sources
            .into_iter()
            .find(|s| s.node == chat.node)
            .ok_or_else(|| "That machine's chat is outside the available history.".to_owned())?;
        if let Some(scope) = &mut query.selection {
            scope.chats = Some(vec![ChatRef {
                source_id: source.id,
                chat_id: chat.chat_id,
            }]);
        }
    }
    query.limits.max_rows = query.limits.max_rows.min(12);
    crate::analytics::query_data(
        &context.app,
        &context.identity,
        None,
        context.asking.clone(),
        &query,
    )
    .await
    .map_err(read_error)
}

fn show(reader: &mut Reader, result: &ResultSet, name: &str) -> String {
    let mut shown = String::new();
    for row in &result.rows {
        let get = |field| text(result, row, field);
        let (Some(node), Some(chat), Some(id)) = (get("node"), get("chat_id"), get("message_id"))
        else {
            continue;
        };
        reader.saw(node, chat, None, id);
        let basis = if name == "decision_history" {
            if get("record_id").is_some() {
                "saved decision"
            } else {
                "recorded choice"
            }
        } else {
            get("kind").unwrap_or("evidence")
        };
        let _ = write!(
            shown,
            "- {basis} | chat_id={chat} | node={node} | message_id={id}"
        );
        if let Some(at) = get("at")
            .or_else(|| get("cited_at"))
            .and_then(|t| t.parse::<jiff::Timestamp>().ok())
        {
            let _ = write!(shown, " | {}", reader.time(at.as_millisecond()));
        }
        let fields: &[(&str, usize)] = match name {
            "decision_history" => &[
                ("statement", 440),
                ("rationale", 440),
                ("state", 80),
                ("review", 80),
                ("decided_by", 80),
            ],
            "trace_change" => &[("relation", 40), ("key", 320), ("repository", 240)],
            "explain_failure" if basis == "tool_failure" => {
                &[("tool", 120), ("program", 100), ("status", 80)]
            }
            _ => &[("role", 32), ("text", 440)],
        };
        for &(field, cap) in fields {
            if let Some(value) = get(field) {
                let _ = write!(shown, " | {field}: {}", line(&Policy::ON.text(value), cap));
            }
        }
        if name == "explain_failure"
            && basis == "tool_failure"
            && let Some(index) = result
                .columns
                .iter()
                .position(|column| column.name == "exit_status")
            && let Some(Scalar::Integer(code)) = row.get(index)
        {
            let _ = write!(shown, " | exit status: {code}");
        }
        shown.push('\n');
    }
    if shown.is_empty() {
        shown.push_str("No matching evidence in the selected history. Missing records do not establish that nothing happened.\n");
    }
    if result.truncated {
        shown.push_str("Only the first matching items are shown.\n");
    }
    for field in &result.provenance.coverage {
        let _ = writeln!(
            shown,
            "{} is current for {} of {} selected chats.",
            field.field, field.current, field.chats
        );
    }
    for warning in &result.warnings {
        let _ = writeln!(shown, "{}", line(&Policy::ON.text(warning), 240));
    }
    shown
}
