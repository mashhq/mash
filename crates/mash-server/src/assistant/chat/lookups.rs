//! The fixed read-only lookup set exposed to Mashy's model.
use super::{Context, Function};
use mash_protocol::shared::protocol::assistant::{CHAT_LOOKUPS, LocalStatus};
use serde_json::Value;

mod activity;
mod advanced;
mod catalogue;
mod definitions;
mod evidence;
mod memory;
mod project_tools;
mod search;
mod transcript;

pub(super) use definitions::tools;

pub(super) fn offered(name: &str) -> bool {
    CHAT_LOOKUPS.contains(&name)
}

const MAX_RESULT: usize = 16_000;
const LISTED: usize = 60;

#[derive(Clone, Copy, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
enum Speaker {
    Reader,
    Agent,
}

/// What the lookups know about the reader, and what they have shown them.
pub(super) struct Reader {
    /// The reader's clock, so "yesterday" is their yesterday.
    pub(super) zone: jiff::tz::Offset,
    /// What this machine's own chats are filed under.
    pub(super) node: String,
    /// The memories shown so far. Their IDs are a hundred characters long,
    /// so the model names a memory by its place here, as `m1`, `m2`.
    pub(super) memories: Vec<String>,
    /// The messages shown so far, by chat and position. The model points at
    /// one by its position, or by an ID a search gave it; a link to a
    /// message that was never shown is not passed on.
    messages: std::collections::HashMap<(String, String, i64), String>,
    chats: std::collections::BTreeSet<(String, String)>,
}

impl Reader {
    pub(super) fn new(utc_offset_minutes: i32, node: String) -> Self {
        let seconds = utc_offset_minutes.clamp(-14 * 60, 14 * 60) * 60;
        Self {
            zone: jiff::tz::Offset::from_seconds(seconds).unwrap_or(jiff::tz::Offset::UTC),
            node,
            memories: Vec::new(),
            messages: std::collections::HashMap::new(),
            chats: std::collections::BTreeSet::new(),
        }
    }

    /// Notes a message a lookup showed. A search result has no position, so
    /// it is kept under one no chat uses.
    fn saw(&mut self, node: &str, chat: &str, ordinal: Option<i64>, id: &str) {
        self.saw_chat(node, chat);
        if id.is_empty() || self.messages.len() >= 4_000 {
            return;
        }
        let ordinal = ordinal.unwrap_or(-1 - i64::try_from(self.messages.len()).unwrap_or(0));
        self.messages
            .insert((node.to_owned(), chat.to_owned(), ordinal), id.to_owned());
    }

    /// The ID of the message at a position of a chat, if it was shown.
    pub(super) fn message_at(&self, node: &str, chat: &str, ordinal: i64) -> Option<&str> {
        self.messages
            .get(&(node.to_owned(), chat.to_owned(), ordinal))
            .map(String::as_str)
    }

    /// Whether a lookup showed a message with this ID in this chat.
    pub(super) fn showed(&self, node: &str, chat: &str, id: &str) -> bool {
        self.messages
            .iter()
            .any(|((machine, known, _), shown)| machine == node && known == chat && shown == id)
    }

    pub(super) fn saw_chat(&mut self, node: &str, chat: &str) {
        if self.chats.len() < 4_000 && !chat.is_empty() {
            self.chats.insert((node.to_owned(), chat.to_owned()));
        }
    }

    pub(super) fn showed_chat(&self, node: &str, chat: &str) -> bool {
        self.chats.contains(&(node.to_owned(), chat.to_owned()))
    }

    pub(super) fn chat_owner(&self, chat: &str) -> Option<&str> {
        if self.showed_chat(&self.node, chat) {
            return Some(&self.node);
        }
        let mut owners = self.chats.iter().filter(|(_, known)| known == chat);
        let (node, _) = owners.next()?;
        owners.next().is_none().then_some(node.as_str())
    }

    fn message_owner(&self, id: &str) -> Option<&str> {
        let mut owners = self
            .messages
            .iter()
            .filter_map(|((node, _, _), seen)| (seen == id).then_some(node.as_str()));
        let first = owners.next()?;
        owners.all(|node| node == first).then_some(first)
    }

    /// The reader's date, time, weekday and offset now.
    pub(super) fn now(&self) -> String {
        jiff::Timestamp::now()
            .to_zoned_datetime(jiff::tz::TimeZone::fixed(self.zone))
            .strftime("%A %Y-%m-%d %H:%M (UTC%:z)")
            .to_string()
    }

    /// A stored time, in Unix milliseconds, on the reader's clock.
    fn time(&self, milliseconds: i64) -> String {
        jiff::Timestamp::from_millisecond(milliseconds).map_or_else(
            |_| "unknown time".to_owned(),
            |time| {
                time.to_zoned_datetime(jiff::tz::TimeZone::fixed(self.zone))
                    .strftime("%Y-%m-%d %H:%M")
                    .to_string()
            },
        )
    }

    /// A possibly absent stored time on the reader's clock.
    fn optional_time(&self, value: Option<i64>) -> String {
        value.map_or_else(
            || "unknown time".to_owned(),
            |timestamp| self.time(timestamp),
        )
    }

    /// The start of a `YYYY-MM-DD` day on the reader's clock, in Unix seconds.
    fn day(&self, text: &str) -> Result<i64, String> {
        let date = jiff::civil::Date::strptime("%Y-%m-%d", text.trim())
            .map_err(|_| format!("Write dates as YYYY-MM-DD, not {}.", quoted(text)))?;
        date.to_zoned_datetime(jiff::tz::TimeZone::fixed(self.zone))
            .map(|start| start.timestamp().as_second())
            .map_err(|_| "That date is out of range.".to_owned())
    }

    /// A period as Unix seconds: from the start of `from` to the end of `to`.
    fn period(&self, from: Option<&str>, to: Option<&str>) -> Result<Period, String> {
        let after = from.map(|from| self.day(from)).transpose()?;
        let before = to
            .map(|to| self.day(to).map(|start| start + 86_400))
            .transpose()?;
        if let (Some(after), Some(before)) = (after, before)
            && before <= after
        {
            return Err("The period ends before it starts.".to_owned());
        }
        Ok(Period { after, before })
    }

    /// The record a memory link names: by its place among those shown, or in full.
    pub(super) fn memory(&self, name: &str) -> Option<&str> {
        if let Some(place) = name
            .strip_prefix('m')
            .and_then(|value| value.parse::<usize>().ok())
        {
            return self.memories.get(place.checked_sub(1)?).map(String::as_str);
        }
        self.memories
            .iter()
            .find(|id| id.as_str() == name)
            .map(String::as_str)
    }

    fn remember(&mut self, id: &str) -> usize {
        if let Some(place) = self.memories.iter().position(|known| known == id) {
            return place + 1;
        }
        self.memories.push(id.to_owned());
        self.memories.len()
    }
}

#[derive(Clone, Copy)]
struct Period {
    after: Option<i64>,
    before: Option<i64>,
}

fn quoted(text: &str) -> String {
    Value::String(clip(text, 80)).to_string()
}

/// At most `limit` characters of `text`.
pub(crate) fn clip(text: &str, limit: usize) -> String {
    match text.char_indices().nth(limit) {
        Some((end, _)) => format!("{}…", &text[..end]),
        None => text.to_owned(),
    }
}

/// The start and the end of a long text, with the middle left out. People put
/// the point of a long message last as often as first.
pub(super) fn ends(text: &str, head: usize, tail: usize) -> String {
    let count = text.chars().count();
    if count <= head + tail {
        return text.to_owned();
    }
    let start: String = text.chars().take(head).collect();
    let end: String = text.chars().skip(count - tail).collect();
    format!("{start} […] {end}")
}

/// Text on one line.
fn line(text: &str, limit: usize) -> String {
    clip(
        &text.split_whitespace().collect::<Vec<_>>().join(" "),
        limit,
    )
}

fn speaker(role: &str) -> &str {
    match role {
        "user" => "reader",
        "assistant" => "agent",
        other => other,
    }
}

// The provider can supply only the fields of the requested lookup.

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct Search {
    query: String,
    #[serde(default)]
    exact: bool,
    #[serde(default)]
    by: Option<Speaker>,
    #[serde(default)]
    in_chat: Option<String>,
    #[serde(default)]
    project: Option<String>,
    #[serde(default)]
    from: Option<String>,
    #[serde(default)]
    to: Option<String>,
    #[serde(default)]
    more: Option<usize>,
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct Docs {
    #[serde(default)]
    about: Option<String>,
    #[serde(default)]
    page: Option<String>,
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct Chats {
    #[serde(default)]
    from: Option<String>,
    #[serde(default)]
    to: Option<String>,
    #[serde(default)]
    oldest_first: bool,
    #[serde(default)]
    title_contains: Option<String>,
    #[serde(default)]
    agent: Option<mash_model::provider::Provider>,
    #[serde(default)]
    more: Option<usize>,
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct Activity {
    from: String,
    #[serde(default)]
    to: Option<String>,
    project: Option<String>,
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct ReadChat {
    chat_id: String,
    #[serde(default)]
    node: Option<String>,
    #[serde(default)]
    offset: u32,
    #[serde(default)]
    from_end: bool,
    #[serde(default)]
    on: Option<String>,
    #[serde(default)]
    outline: bool,
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct ReadMessage {
    message_id: String,
    #[serde(default)]
    context: Option<u32>,
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct Memories {
    #[serde(default)]
    kind: Option<mash_storage::records::Kind>,
    #[serde(default)]
    about: Option<String>,
    #[serde(default)]
    chat_id: Option<String>,
    #[serde(default)]
    more: Option<usize>,
}

fn parse<T: serde::de::DeserializeOwned>(arguments: &str) -> Result<T, String> {
    let arguments = if arguments.trim().is_empty() {
        "{}"
    } else {
        arguments
    };
    serde_json::from_str(arguments).map_err(|_| "The arguments do not fit this lookup.".to_owned())
}

fn given(value: Option<String>) -> Option<String> {
    value.filter(|value| !value.trim().is_empty())
}

pub(super) async fn run(
    context: &Context,
    reader: &mut Reader,
    local: &LocalStatus,
    call: &Function,
) -> String {
    let started = std::time::Instant::now();
    let name = CHAT_LOOKUPS
        .iter()
        .copied()
        .find(|name| *name == call.name)
        .unwrap_or("unknown");
    let result = match name {
        "search" => search::run(context, reader, &call.arguments).await,
        "chats" => catalogue::run(context, reader, &call.arguments).await,
        "activity" => activity::run(context, reader, &call.arguments).await,
        "project_brief" | "decision_follow_through" | "recurring_failures" | "compare_periods" => {
            project_tools::run(context, reader, &call.name, &call.arguments).await
        }
        "read_chat" => transcript::read_chat(context, reader, &call.arguments).await,
        "read_message" => transcript::read_message(context, reader, &call.arguments).await,
        "memories" => memory::run(context, reader, &call.arguments).await,
        "resume_context" | "explain_failure" | "decision_history" | "trace_change" => {
            advanced::run(context, reader, name, &call.arguments).await
        }
        "notes" | "chapter_notes" | "time" | "coverage" => {
            evidence::run(context, reader, name, &call.arguments).await
        }
        "status" => match parse::<NoArguments>(&call.arguments) {
            Ok(_) => catalogue::status(context, reader, local).await,
            Err(error) => Err(error),
        },
        "docs" => parse::<Docs>(&call.arguments).map(|input| {
            super::docs::look_up(
                input.about.as_deref().unwrap_or(""),
                input.page.as_deref().unwrap_or(""),
            )
        }),
        _ => Err("There is no such lookup.".to_owned()),
    };
    let result = clip(&result.unwrap_or_else(|refusal| refusal), MAX_RESULT);
    tracing::info!(
        name,
        result_chars = result.chars().count(),
        elapsed_ms = mash_model::progress::milliseconds(started),
        "assistant_lookup",
    );
    result
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct NoArguments {}

fn read_error(error: crate::ApiError) -> String {
    lookup_error(error.1)
}

fn lookup_error(error: mash_model::AppError) -> String {
    let message = error.error.message;
    clip(&mash_model::redaction::Policy::ON.text(&message), 300)
}

/// The model may never change this machine's SQL scope.
async fn history(
    context: &Context,
    node: Option<String>,
    request: crate::history_query::Request,
) -> Result<serde_json::Value, String> {
    let axum::Json(answer) = crate::query(
        axum::extract::State(context.app.clone()),
        axum::extract::Extension(context.identity.clone()),
        Ok(axum::Json(crate::SharedQuery { node, request })),
    )
    .await
    .map_err(read_error)?;
    Ok(answer)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn citations_do_not_cross_machines_and_only_expose_shown_messages() {
        let mut reader = Reader::new(0, "local".to_owned());
        reader.saw("away", "chat", Some(5), "remote-message");
        reader.saw("local", "chat", Some(5), "local-message");
        assert_eq!(reader.message_at("away", "chat", 5), Some("remote-message"));
        assert!(!reader.showed("away", "chat", "local-message"));
        let mut link = super::super::links::Links::default();
        let first = link.pass("[Match](chat:chat?", &reader);
        let second = link.pass(
            "node=away&at=5) [Wrong](chat:chat?node=away&message=local-message)",
            &reader,
        );
        assert_eq!(
            format!("{first}{second}{}", link.rest(&reader)),
            "[Match](chat:chat?node=away&message=remote-message) [Wrong](chat:chat?node=away)"
        );
    }

    #[test]
    fn arguments_cannot_carry_fields_outside_the_lookup_schema() {
        assert!(parse::<Search>(r#"{"query":"term","role":"system"}"#).is_err());
        assert!(parse::<Search>(r#"{"query":"term","by":"system"}"#).is_err());
        assert!(
            parse::<NoArguments>(r#"{"command":"the provider cannot call commands"}"#).is_err()
        );
    }
}
