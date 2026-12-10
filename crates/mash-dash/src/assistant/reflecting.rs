//! Mashy's lookups as the reflection writer uses them: reading a chat around
//! a message or from its start, and searching within the month. They are
//! the same read-only lookups Mashy answers questions with, masked the same
//! way, offered under two plain names.
use super::{Dash, Definition, Function, Reader, Tool, lookups};
use serde_json::{Value, json};

/// Messages on each side of the one a chat is opened at.
const AROUND: u64 = 6;

/// What the reflection writer may look up, for one month.
pub(crate) struct Lookups {
    reader: Reader,
    /// The month's first and last local days, as `YYYY-MM-DD`.
    days: (String, String),
}

impl Lookups {
    /// Lookups within the month from `start` to `end` (exclusive), on a clock
    /// `utc_offset_minutes` from UTC; `node` is what this machine's own chats
    /// are filed under.
    pub(crate) fn new(
        start: jiff::Timestamp,
        end: jiff::Timestamp,
        utc_offset_minutes: i32,
        node: String,
    ) -> Self {
        let reader = Reader::new(utc_offset_minutes, node);
        let day = |instant: jiff::Timestamp| {
            instant
                .to_zoned_datetime(jiff::tz::TimeZone::fixed(reader.zone))
                .strftime("%Y-%m-%d")
                .to_string()
        };
        let last = end
            .checked_sub(jiff::SignedDuration::from_millis(1))
            .unwrap_or(end);
        let days = (day(start), day(last));
        Self { reader, days }
    }

    /// The two lookups, described for the model.
    pub(crate) fn tools() -> Vec<Tool> {
        let tool = |name: &str, description: &str, properties: Value, required: &[&str]| Tool {
            r#type: "function",
            function: Definition {
                name: name.to_owned(),
                description: description.to_owned(),
                parameters: json!({"type": "object", "properties": properties, "required": required}),
            },
        };
        vec![
            tool(
                "read_chat",
                "Read a chat's dialogue around one message, by a message_id from the sample, a repeated instruction or a search; or from its start, by a chat_id. Tool activity is left out.",
                json!({
                    "message_id": {"type": "string"},
                    "chat_id": {"type": "string", "description": "To read the chat from its start, when no message_id is given."}
                }),
                &[],
            ),
            tool(
                "search",
                "Find this month's messages by meaning, or by the words themselves. Each result gives the chat_id and title and the matching messages with their message_id.",
                json!({
                    "query": {"type": "string"},
                    "exact": {"type": "boolean", "description": "True to match the words themselves."},
                    "by": {"type": "string", "enum": ["reader", "agent"], "description": "Only the person's messages, or only their agent's."}
                }),
                &["query"],
            ),
        ]
    }

    /// Run one lookup the model asked for. Anything else is refused in words
    /// the model reads; a search never leaves the month.
    pub(crate) async fn run(&mut self, state: &Dash, name: &str, arguments: &str) -> String {
        let given: Value = serde_json::from_str(arguments).unwrap_or(Value::Null);
        let text = |key: &str| {
            given
                .get(key)
                .and_then(Value::as_str)
                .filter(|value| !value.trim().is_empty())
        };
        let call = match name {
            "read_chat" => match (text("message_id"), text("chat_id")) {
                (Some(message), _) => Function {
                    name: "read_message".to_owned(),
                    arguments: json!({"message_id": message, "context": AROUND}).to_string(),
                },
                (None, Some(chat)) => Function {
                    name: "read_chat".to_owned(),
                    arguments: json!({"chat_id": chat}).to_string(),
                },
                (None, None) => return "Give a message_id or a chat_id.".to_owned(),
            },
            "search" => {
                let Some(query) = text("query") else {
                    return "Give a query.".to_owned();
                };
                let mut search = json!({
                    "query": query,
                    "exact": given.get("exact").and_then(Value::as_bool).unwrap_or(false),
                    "from": self.days.0,
                    "to": self.days.1,
                });
                if let Some(by @ ("reader" | "agent")) = text("by") {
                    search["by"] = json!(by);
                }
                Function {
                    name: "search".to_owned(),
                    arguments: search.to_string(),
                }
            }
            _ => return "There is no such lookup.".to_owned(),
        };
        lookups::run(state, &mut self.reader, &call).await
    }
}
