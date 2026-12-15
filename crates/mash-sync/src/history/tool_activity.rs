//! Derive queryable invocation measurements in the history-write transaction.
use super::derived::Table;
use crate::{AppError, provider::Provider, redaction::Policy, shared::server::Identity};
use mash_silver::tool_activity::{DurationStatus, Entry, PairingStatus, ToolCall};
use sqlx::PgConnection;
use std::collections::{HashMap, HashSet};

/// An endpoint message's timestamp and turn.
type Endpoint = (Option<i64>, Option<String>);

/// What the activity derivation needs of one tool row: the message that
/// places it in a session, and when it ran.
pub(super) struct Run {
    /// The calling message, else the result's.
    pub message: Option<String>,
    /// When it ran, as the `tool_calls` view gives it: the recorded start, else
    /// the calling message's time; the end adds a measured or derived duration.
    pub interval: Option<(i64, i64)>,
}

/// Derives the chat's tool rows and returns each row's run.
pub(super) async fn derive(
    connection: &mut PgConnection,
    identity: &Identity,
    chat_id: &str,
    provider: Provider,
    messages: &super::derivation::Inputs,
    turns: &HashMap<String, String>,
) -> Result<Vec<Run>, AppError> {
    let (wanted, runs) = compute(chat_id, provider, messages, turns).await?;
    super::derived::write(connection, identity, Table::ToolActivity, chat_id, wanted).await?;
    Ok(runs)
}

/// The chat's tool rows, each as the JSON `derived::write` takes, and their
/// runs; reads and writes nothing.
pub(super) async fn compute(
    chat_id: &str,
    provider: Provider,
    messages: &super::derivation::Inputs,
    turns: &HashMap<String, String>,
) -> Result<(Vec<serde_json::Value>, Vec<Run>), AppError> {
    let (entries, programs) = read(chat_id, provider, messages, turns)?;
    let exits = exits(messages);
    let (rows, endpoints) = crate::blocking(move || {
        let trees: HashSet<_> = entries
            .iter()
            .filter(|entry| entry.parent.is_some())
            .map(|entry| entry.chat_id.clone())
            .collect();
        let rows = mash_silver::tool_activity::rows("", &entries, &trees)?;
        // Each row keeps its endpoint messages' own time and turn, which
        // decide whether an analytical selection holds that endpoint.
        let endpoints: HashMap<String, Endpoint> = entries
            .into_iter()
            .map(|entry| (entry.id, (entry.created_at, entry.turn_id)))
            .collect();
        Ok::<_, AppError>((rows, endpoints))
    })
    .await?;
    let wanted = rows
        .into_iter()
        .map(|row| {
            let endpoint = |id: &Option<String>| {
                id.as_ref()
                    .and_then(|id| endpoints.get(id))
                    .cloned()
                    .unwrap_or_default()
            };
            let (call, result) = (
                endpoint(&row.call_message_id),
                endpoint(&row.result_message_id),
            );
            let program = row
                .call_message_id
                .clone()
                .and_then(|message| programs.get(&(message, row.call_id.clone())))
                .and_then(Option::as_ref);
            // The result states the exit status; an item carrying both ends,
            // or a call with no separate result, may state it itself.
            let exit = row
                .result_message_id
                .as_ref()
                .or(row.call_message_id.as_ref())
                .and_then(|message| exits.get(message).copied());
            Wanted::new(row, call, result, program, exit)
        })
        .collect::<Result<Vec<_>, _>>()?;
    let runs = wanted.iter().map(Wanted::run).collect();
    let wanted = wanted
        .iter()
        .map(serde_json::to_value)
        .collect::<Result<Vec<_>, _>>()
        .map_err(|_| AppError::internal("could not encode a tool row"))?;
    Ok((wanted, runs))
}

/// Each message's recorded exit status, where it holds one tool endpoint:
/// a status in a combined body cannot be given to one of several.
fn exits(messages: &[super::derivation::Input]) -> HashMap<String, i64> {
    messages
        .iter()
        .filter(|message| {
            let tools = &message.tools.0;
            tools.tool_calls.len() <= 1
                && tools.tool_results.len() <= 1
                && !(tools.tool_calls.is_empty() && tools.tool_results.is_empty())
        })
        .filter_map(|message| {
            mash_model::program::exit_status(&message.content)
                .map(|code| (message.id.clone(), code))
        })
        .collect()
}

/// Each call's program. A Codex command item records its command in its own
/// body rather than in the call's arguments.
fn programs_of(
    activity: &crate::tools::Activity,
    content: &str,
) -> Vec<Option<mash_model::program::Program>> {
    let single = activity.tool_calls.len() == 1;
    activity
        .tool_calls
        .iter()
        .map(|call| {
            mash_model::program::of(call).or_else(|| {
                (single && call.input.is_none())
                    .then(|| crate::tools::ToolCall {
                        input: Some(serde_json::Value::String(content.to_owned())),
                        ..call.clone()
                    })
                    .and_then(|call| mash_model::program::of(&call))
            })
        })
        .collect()
}

/// Each shell call's program by its message and call ID; `None` where two
/// calls of one message share that key.
type Programs = HashMap<(String, Option<String>), Option<mash_model::program::Program>>;

/// The tool derivation's entries, from each message and the turn it was
/// just given.
fn read(
    chat_id: &str,
    provider: Provider,
    messages: &[super::derivation::Input],
    turns: &HashMap<String, String>,
) -> Result<(Vec<Entry>, Programs), AppError> {
    let mut entries = Vec::new();
    let mut programs = Programs::new();
    for message in messages {
        let mut activity = message.tools.0.clone();
        let restored = if provider == Provider::Codex && !activity.is_empty() {
            mash_silver::codex_store::items::restore_execution(&message.content, &mut activity)
        } else {
            None
        };
        // Read before the arguments are dropped below; keyed by the call ID
        // as the row will carry it, masked like the rest.
        let read = programs_of(&activity, &message.content);
        activity.validate()?;
        activity.map_strings(|text| super::value::analytical(&Policy::ON.text(text)));
        activity.model = None;
        for (call, program) in activity.tool_calls.iter_mut().zip(read) {
            call.input = None;
            if program.is_some() {
                programs
                    .entry((message.id.clone(), call.call_id.clone()))
                    .and_modify(|kept| *kept = None)
                    .or_insert(program);
            }
        }
        entries.push(Entry {
            id: message.id.clone(),
            chat_id: chat_id.to_owned(),
            turn_id: turns.get(&message.id).cloned(),
            ordinal: message.ordinal,
            parent: message.context_parent.clone(),
            created_at: message.created_at,
            activity,
            kind: restored.as_ref().map(|value| value.kind.to_owned()),
            result_name: restored
                .and_then(|value| value.result_name)
                .map(|name| super::value::analytical(&Policy::ON.text(&name))),
        });
    }
    Ok((entries, programs))
}

/// One derived row, in the order of `derived::Table::ToolActivity`'s columns.
#[derive(serde::Serialize)]
struct Wanted {
    id: String,
    chat_id: String,
    turn_id: Option<String>,
    call_id: Option<String>,
    tool_name: Option<String>,
    tool_kind: Option<String>,
    call_message_id: Option<String>,
    result_message_id: Option<String>,
    status: Option<String>,
    duration_ms: Option<u64>,
    started_at: Option<i64>,
    completed_at: Option<i64>,
    duration_source: Option<&'static str>,
    duration_message_id: Option<String>,
    pairing_status: &'static str,
    duration_status: &'static str,
    call_execution: Option<serde_json::Value>,
    result_execution: Option<serde_json::Value>,
    call_created_at: Option<i64>,
    call_turn_id: Option<String>,
    result_created_at: Option<i64>,
    result_turn_id: Option<String>,
    program: Option<String>,
    program_status: Option<&'static str>,
    exit_status: Option<i64>,
}

impl Wanted {
    fn new(
        row: ToolCall,
        call: Endpoint,
        result: Endpoint,
        program: Option<&mash_model::program::Program>,
        exit_status: Option<i64>,
    ) -> Result<Self, AppError> {
        let execution = |value: Option<crate::tools::Execution>| {
            value
                .map(serde_json::to_value)
                .transpose()
                .map_err(|_| AppError::internal("could not encode a tool execution"))
        };
        Ok(Self {
            id: row.id,
            chat_id: row.chat_id,
            turn_id: row.turn_id,
            call_id: row.call_id,
            tool_name: row.tool_name,
            tool_kind: row.tool_kind,
            call_message_id: row.call_message_id,
            result_message_id: row.result_message_id,
            status: row.status,
            duration_ms: row.duration_ms,
            started_at: row.started_at,
            completed_at: row.completed_at,
            duration_source: row.duration_source.map(|source| match source {
                crate::tools::DurationSource::Provider => "provider",
                crate::tools::DurationSource::ExecutionBoundaries => "execution_boundaries",
                crate::tools::DurationSource::MessageBoundaries => "message_boundaries",
            }),
            duration_message_id: row.duration_message_id,
            pairing_status: match row.pairing_status {
                PairingStatus::Paired => "paired",
                PairingStatus::CallOnly => "call_only",
                PairingStatus::ResultOnly => "result_only",
                PairingStatus::Ambiguous => "ambiguous",
            },
            duration_status: match row.duration_status {
                DurationStatus::Measured => "measured",
                DurationStatus::Derived => "derived",
                DurationStatus::Missing => "missing",
                DurationStatus::Ambiguous => "ambiguous",
            },
            call_execution: execution(row.call_execution)?,
            result_execution: execution(row.result_execution)?,
            call_created_at: call.0,
            call_turn_id: call.1,
            result_created_at: result.0,
            result_turn_id: result.1,
            program: program.and_then(|program| program.name().map(str::to_owned)),
            program_status: program.map(mash_model::program::Program::status),
            exit_status,
        })
    }

    fn run(&self) -> Run {
        let start = self.started_at.or_else(|| {
            self.completed_at
                .is_none()
                .then_some(self.call_created_at)
                .flatten()
                .filter(|time| *time >= 0)
        });
        let duration = matches!(self.duration_status, "measured" | "derived")
            .then_some(self.duration_ms)
            .flatten()
            .and_then(|duration| i64::try_from(duration).ok());
        Run {
            message: self
                .call_message_id
                .clone()
                .or_else(|| self.result_message_id.clone()),
            interval: start
                .zip(duration)
                .and_then(|(start, duration)| Some((start, start.checked_add(duration)?)))
                .filter(|(start, end)| end > start),
        }
    }
}
