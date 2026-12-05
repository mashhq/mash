//! `OpenCode`'s native session/project database and its two upstream message layouts.
use super::{Chat, HistorySource, NormalizedMessage, ParsedFile, SourceIdentity, sqlite_source};
use crate::{AppError, provider::Provider, role::Role};
use rusqlite::{Connection, OptionalExtension};
use serde::Deserialize;
use std::path::Path;

mod limits;
mod stored;
#[cfg(test)]
mod tests;
use limits::Budget;
use stored::has_table;

pub fn discover(path: &Path) -> Result<Vec<HistorySource>, AppError> {
    let connection = sqlite_source::open(path)?;
    let tables = session_tables(&connection)?;
    if tables.is_empty() {
        return Ok(Vec::new());
    }
    // Upstream moved sessions to `session_v2`; both layouts can coexist in one
    // database while older sessions are still being read.
    let query = format!(
        "SELECT id, MAX(time_updated) AS time_updated FROM ({}) GROUP BY id ORDER BY id",
        tables
            .iter()
            .map(|table| format!("SELECT id,time_updated FROM {table}"))
            .collect::<Vec<_>>()
            .join(" UNION ALL ")
    );
    let mut statement = connection.prepare(&query).map_err(AppError::database)?;
    let rows = statement
        .query_map([], |row| {
            Ok((
                row.get::<_, String>("id")?,
                row.get::<_, i64>("time_updated")?,
            ))
        })
        .map_err(AppError::database)?
        .collect::<Result<Vec<_>, _>>()
        .map_err(AppError::database)?;
    rows.into_iter().map(|(session, activity)| {
        if session.trim().is_empty() { return Err(AppError::configuration("OpenCode session identity is empty")); }
        let activity_ns = activity.checked_mul(1_000_000).filter(|n| *n >= 0)
            .ok_or_else(|| AppError::configuration("OpenCode session activity is out of range"))?;
        let bytes: i64 = if uses_current(&connection, &session)? {
            connection.query_row("SELECT COALESCE(SUM(length(CAST(data AS BLOB))),0) FROM session_message WHERE session_id=?1",
                [&session], |row| row.get(0)).map_err(AppError::database)?
        } else {
            connection.query_row("SELECT (SELECT COALESCE(SUM(length(CAST(data AS BLOB))),0) FROM message WHERE session_id=?1)
                +(SELECT COALESCE(SUM(length(CAST(data AS BLOB))),0) FROM part WHERE session_id=?1)",
                [&session], |row| row.get(0)).map_err(AppError::database)?
        };
        Ok(HistorySource { content: None, identity: SourceIdentity {path:path.to_path_buf(),session:Some(session)},
            activity_ns:Some(activity_ns), dependencies:Vec::new(), estimated_bytes:Some(u64::try_from(bytes)
                .map_err(|_| AppError::configuration("invalid OpenCode session byte count"))?) })
    }).collect()
}

/// Session tables present in this database, newest layout first.
fn session_tables(connection: &Connection) -> Result<Vec<&'static str>, AppError> {
    let mut tables = Vec::new();
    for table in ["session_v2", "session"] {
        if has_table(connection, table)? {
            tables.push(table);
        }
    }
    Ok(tables)
}

/// Table holding this session, preferring the current layout.
fn session_table(connection: &Connection, session: &str) -> Result<Option<&'static str>, AppError> {
    for table in session_tables(connection)? {
        let exists: bool = connection
            .query_row(
                &format!("SELECT EXISTS(SELECT 1 FROM {table} WHERE id=?1)"),
                [session],
                |row| row.get(0),
            )
            .map_err(AppError::database)?;
        if exists {
            return Ok(Some(table));
        }
    }
    Ok(None)
}

fn uses_current(connection: &Connection, session: &str) -> Result<bool, AppError> {
    if !has_table(connection, "session_message")? {
        return Ok(false);
    }
    connection
        .query_row(
            "SELECT EXISTS(SELECT 1 FROM session_message WHERE session_id=?1)",
            [session],
            |row| row.get(0),
        )
        .map_err(AppError::database)
}

#[derive(Deserialize)]
#[serde(rename_all = "kebab-case")]
enum Kind {
    User,
    Assistant,
    Synthetic,
    System,
    Shell,
    Compaction,
    AgentSwitched,
    ModelSwitched,
    #[serde(other)]
    Unknown,
}

#[derive(Deserialize)]
struct Text {
    text: String,
}
#[derive(Deserialize)]
struct User {
    text: String,
    #[serde(default)]
    files: Vec<Attachment>,
}
#[derive(Deserialize)]
struct Attachment {
    /// External files carry a URI; inline images carry base64 data instead and
    /// are not addressable, so they are omitted from the projection.
    #[serde(default)]
    uri: Option<String>,
    name: Option<String>,
    description: Option<String>,
}
#[derive(Deserialize)]
struct Assistant {
    model: Option<RecordedModel>,
    #[serde(default)]
    content: Vec<Part>,
}
#[derive(Deserialize)]
struct Shell {
    command: String,
    output: String,
}
#[derive(Deserialize)]
struct Compaction {
    summary: String,
    /// Older databases carry a `recent` excerpt; current ones omit it.
    #[serde(default)]
    recent: Option<String>,
}
#[derive(Deserialize)]
struct LegacyMessage {
    role: Role,
    #[serde(rename = "modelID")]
    model_id: Option<String>,
}

#[derive(Deserialize)]
struct RecordedModel {
    id: String,
}

struct Session {
    /// A session not yet given a title has none.
    title: Option<String>,
    project: String,
    repository: Option<String>,
    created_at: i64,
    updated_at: i64,
}

// Both layouts use typed text, reasoning and tool parts. Tool arguments and unknown
// result shapes stay opaque provider-owned JSON; none of it enters the search projection.
#[derive(Deserialize)]
#[serde(tag = "type", rename_all = "kebab-case")]
enum Part {
    Text {
        text: String,
        #[serde(default)]
        synthetic: bool,
        #[serde(default)]
        ignored: bool,
    },
    Reasoning {
        text: String,
    },
    Tool {
        time: Option<ToolTime>,
        /// The call's identity in the current layout.
        #[serde(default)]
        id: Option<String>,
        /// The call's identity in the legacy layout.
        #[serde(default, rename = "callID")]
        call_id: Option<String>,
        #[serde(default)]
        name: Option<String>,
        #[serde(default)]
        tool: Option<String>,
        state: ToolState,
    },
    File {
        #[serde(default)]
        filename: Option<String>,
        #[serde(default)]
        name: Option<String>,
        #[serde(default)]
        url: Option<String>,
        #[serde(default)]
        uri: Option<String>,
    },
    #[serde(other)]
    Unknown,
}

#[derive(Default, Deserialize)]
#[serde(rename_all = "kebab-case")]
enum ToolStatus {
    Completed,
    Error,
    /// Pending, streaming, running and any later state: no result yet.
    #[default]
    #[serde(other)]
    Unsettled,
}

#[derive(Deserialize)]
struct ToolState {
    time: Option<LegacyToolTime>,
    #[serde(default)]
    status: ToolStatus,
    /// An object once the call runs; a partial string while it streams.
    #[serde(default)]
    input: Option<serde_json::Value>,
    /// The legacy layout's result text.
    #[serde(default)]
    output: Option<Loose>,
    /// The current layout's result.
    #[serde(default)]
    content: Vec<ToolContent>,
    #[serde(default)]
    error: Option<ToolError>,
}

#[derive(Deserialize)]
struct ToolTime {
    ran: Option<i64>,
    completed: Option<i64>,
}

#[derive(Deserialize)]
struct LegacyToolTime {
    start: Option<i64>,
    end: Option<i64>,
}

impl ToolState {
    fn execution(&self, time: Option<ToolTime>) -> Option<crate::tools::Execution> {
        let status = match self.status {
            ToolStatus::Completed => Some("completed".to_owned()),
            ToolStatus::Error => Some("error".to_owned()),
            ToolStatus::Unsettled => None,
        };
        let (start, end) = match time {
            Some(time) => (time.ran, time.completed),
            None => self
                .time
                .as_ref()
                .map_or((None, None), |time| (time.start, time.end)),
        };
        crate::tools::Execution::boundaries(status, start, end).present()
    }
}

/// Text where upstream documents text, kept as JSON when it is something else.
#[derive(Deserialize)]
#[serde(untagged)]
enum Loose {
    Text(String),
    Other(serde_json::Value),
}

impl Loose {
    fn text(self) -> String {
        match self {
            Self::Text(text) => text,
            Self::Other(value) => value.to_string(),
        }
    }
}

#[derive(Deserialize)]
#[serde(tag = "type", rename_all = "kebab-case")]
enum ToolContent {
    Text {
        text: String,
    },
    File {
        uri: String,
        #[serde(default)]
        name: Option<String>,
    },
    #[serde(other)]
    Unknown,
}

/// The legacy layout records a message; the current one a structured error.
#[derive(Deserialize)]
#[serde(untagged)]
enum ToolError {
    Structured { message: String },
    Other(Loose),
}

impl ToolState {
    /// The result's text and whether it failed, once the call has settled.
    /// A state without a known status still counts when it carries a result.
    fn result(self) -> Option<(String, Option<bool>)> {
        let mut lines = Vec::new();
        lines.extend(self.output.map(Loose::text));
        for content in self.content {
            match content {
                ToolContent::Text { text } => lines.push(text),
                ToolContent::File { uri, name } => {
                    lines.push(format!("File {}: {uri}", name.unwrap_or_default()));
                }
                ToolContent::Unknown => {}
            }
        }
        lines.extend(self.error.map(|error| match error {
            ToolError::Structured { message } => message,
            ToolError::Other(other) => other.text(),
        }));
        let is_error = match self.status {
            ToolStatus::Completed => Some(false),
            ToolStatus::Error => Some(true),
            ToolStatus::Unsettled if lines.is_empty() => return None,
            ToolStatus::Unsettled => None,
        };
        Some((lines.join("\n"), is_error))
    }
}

#[derive(Default)]
struct Content {
    attachments: Vec<crate::attachments::Source>,
    canonical: Vec<String>,
    prose: Vec<String>,
    retained: usize,
}
impl Content {
    fn append(&mut self, canonical: String, prose: Option<String>) -> Result<(), AppError> {
        let bytes = canonical.len()
            + std::mem::size_of::<String>()
            + prose
                .as_ref()
                .map_or(0, |text| text.len() + std::mem::size_of::<String>());
        let retained = self
            .retained
            .checked_add(bytes)
            .ok_or_else(limits::invalid)?;
        if retained > limits::MAX_RETAINED_BYTES {
            return Err(limits::invalid());
        }
        self.retained = retained;
        self.canonical.push(canonical);
        self.prose.extend(prose);
        Ok(())
    }

    fn text(text: String, searchable: bool) -> Result<Self, AppError> {
        let mut content = Self::default();
        let prose = searchable.then(|| text.clone());
        content.append(text, prose)?;
        Ok(content)
    }
}

/// One stored message. A provider message holding reasoning, text and tool
/// parts becomes several, in the order of its parts.
struct Piece {
    /// Distinguishes this piece within its provider message. The first run of
    /// text has none, so it keeps the provider message's own identity.
    suffix: Option<String>,
    role: Role,
    content: Content,
    tools: crate::tools::Activity,
}

impl Piece {
    fn whole(role: Role, content: Content) -> Self {
        Self {
            suffix: None,
            role,
            content,
            tools: crate::tools::Activity::default(),
        }
    }
}

/// Splits a provider message's parts into stored messages.
struct Pieces {
    role: Role,
    /// Messages already complete, in order.
    settled: Vec<Piece>,
    /// The run of text and file parts being collected, with its first part's key.
    run: Option<(String, Content)>,
    /// Text `OpenCode` injected into a prompt, kept apart from what was typed.
    injected: Content,
    /// Whether a run has already taken the provider message's identity.
    named: bool,
}

impl Pieces {
    fn new(role: Role) -> Self {
        Self {
            role,
            settled: Vec::new(),
            run: None,
            injected: Content::default(),
            named: false,
        }
    }

    fn run(&mut self, key: &str) -> &mut Content {
        &mut self
            .run
            .get_or_insert_with(|| (key.to_owned(), Content::default()))
            .1
    }

    fn flush(&mut self) {
        if let Some((key, content)) = self.run.take() {
            let suffix = std::mem::replace(&mut self.named, true).then(|| format!("text:{key}"));
            self.settled.push(Piece {
                suffix,
                ..Piece::whole(self.role.clone(), content)
            });
        }
    }

    /// `key` identifies the part within its message and stays the same when
    /// the message is read again: the part's row in the legacy layout, its
    /// position in the current one.
    fn part(&mut self, key: &str, part: Part) -> Result<(), AppError> {
        match part {
            Part::Text {
                text,
                synthetic,
                ignored,
            } => {
                if (synthetic || ignored) && self.role == Role::User {
                    self.injected.append(text, None)
                } else {
                    let prose = (!synthetic && !ignored).then(|| text.clone());
                    self.run(key).append(text, prose)
                }
            }
            Part::Reasoning { text } => {
                self.flush();
                if !text.trim().is_empty() {
                    self.settled.push(Piece {
                        suffix: Some(format!("reasoning:{key}")),
                        ..Piece::whole(
                            Role::Assistant,
                            Content::text(format!("[Thinking] {text}"), false)?,
                        )
                    });
                }
                Ok(())
            }
            Part::Tool {
                time,
                id,
                call_id,
                name,
                tool,
                state,
            } => {
                self.flush();
                let call_id = call_id.or(id);
                let execution = state.execution(time);
                let name = name.or(tool);
                let label = name.as_deref().unwrap_or_default();
                let text = state.input.as_ref().map_or_else(
                    || format!("Tool: {label}"),
                    |input| format!("Tool: {label}\n{input}"),
                );
                let mut tools = crate::tools::Activity::call(
                    name.as_deref(),
                    call_id.as_deref(),
                    state.input.as_ref(),
                );
                tools.tool_calls[0].execution = execution;
                self.settled.push(Piece {
                    suffix: Some(format!("tool:{key}")),
                    role: Role::Assistant,
                    content: Content::text(text, false)?,
                    tools,
                });
                if let Some((text, is_error)) = state.result() {
                    self.settled.push(Piece {
                        suffix: Some(format!("result:{key}")),
                        role: Role::Tool,
                        content: Content::text(text, false)?,
                        tools: crate::tools::Activity::result(call_id.as_deref(), is_error),
                    });
                }
                Ok(())
            }
            Part::File {
                filename,
                name,
                url,
                uri,
            } => {
                let content = self.run(key);
                content.attachments.push(crate::attachments::url(
                    filename.as_deref().or(name.as_deref()).unwrap_or("file"),
                    url.as_deref().or(uri.as_deref()).unwrap_or(""),
                ));
                content.append(
                    format!(
                        "File {}: {}",
                        filename.or(name).unwrap_or_default(),
                        url.or(uri).unwrap_or_default()
                    ),
                    None,
                )
            }
            Part::Unknown => Ok(()),
        }
    }

    fn finish(mut self) -> Vec<Piece> {
        self.flush();
        if !self.injected.canonical.is_empty() {
            self.settled.push(Piece {
                suffix: Some("synthetic".to_owned()),
                ..Piece::whole(Role::System, self.injected)
            });
        }
        self.settled
    }
}

fn normalize(
    source: &SourceIdentity,
    id: &str,
    created: i64,
    piece: Piece,
    messages: &mut Vec<NormalizedMessage>,
    budget: &mut Budget,
) -> Result<(), AppError> {
    let Piece {
        suffix,
        role,
        content,
        tools,
    } = piece;
    if created < 0 {
        return Err(AppError::configuration(
            "invalid OpenCode message timestamp",
        ));
    }
    let canonical = content.canonical.join("\n");
    if canonical.trim().is_empty() {
        return Ok(());
    }
    let key = source.key();
    let mut identity = vec![Provider::Opencode.as_str(), &key, id];
    identity.extend(suffix.as_deref());
    let message = NormalizedMessage {
        attachments: content.attachments,
        id: super::parsers::stable_id("message", &identity),
        ordinal: i64::try_from(messages.len())
            .map_err(|_| AppError::internal("too many OpenCode messages"))?,
        context: crate::message_context::MessageContext::Linear,
        dialogue_text: Some(
            crate::dialogue::visible(&role, &content.prose.join("\n")).into_owned(),
        ),
        role,
        content: canonical,
        created_at: Some(created),
        tools,
    };
    // A call's arguments are held twice: as text and as structured input.
    budget.retain(
        std::mem::size_of::<NormalizedMessage>()
            + message.id.len()
            + message.content.len()
            + if message.tools.tool_calls.is_empty() {
                0
            } else {
                message.content.len()
            }
            + message.dialogue_text.as_ref().map_or(0, String::len),
    )?;
    messages.push(message);
    Ok(())
}

mod reading;
pub use reading::parse;
