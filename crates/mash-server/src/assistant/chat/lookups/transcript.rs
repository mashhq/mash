//! Masked dialogue around a message or within one bounded transcript window.
use super::{
    Context, MAX_RESULT, ReadChat, ReadMessage, Reader, ends, given, history, line, parse,
    read_error, speaker,
};
use axum::{
    Json,
    extract::{Extension, State},
};
use mash_model::redaction::Policy;
use mash_protocol::shared::protocol::{ChatPage, HistoryWindow, View};
use mash_storage::{
    history_query::{self, Order, Target},
    storage::MessageContent,
};
use std::fmt::Write as _;

const MAX_MESSAGE: usize = 1_500;
const MAX_OUTLINED: usize = 320;
const PAGE: u32 = 400;
const OUTLINE: u32 = 2_500;

/// Harness text that agent tools wrap into the reader's messages.
static WRAPPED: std::sync::LazyLock<Option<regex::Regex>> = std::sync::LazyLock::new(|| {
    regex::Regex::new(
        r"(?s)<(system-reminder|task-notification|local-command-stdout|local-command-caveat)>.*?</(system-reminder|task-notification|local-command-stdout|local-command-caveat)>",
    )
    .ok()
});

/// What a message says, when it is dialogue: tool calls, tool output, an
/// agent's notes to itself and harness text are not.
fn said(message: &mash_storage::storage::Message) -> Option<(&'static str, String)> {
    let who = match message.role.as_str() {
        "user" => "reader",
        "assistant" => "agent",
        _ => return None,
    };
    if !message.tools.tool_calls.is_empty() || !message.tools.tool_results.is_empty() {
        return None;
    }
    let content = match WRAPPED.as_ref() {
        Some(wrapped) => wrapped.replace_all(&message.content, " ").into_owned(),
        None => message.content.clone(),
    };
    let content = content.trim();
    if content.is_empty() || content.starts_with("[Thinking]") || content.starts_with("Reasoning:")
    {
        return None;
    }
    Some((who, Policy::ON.text(content)))
}

async fn page(
    context: &Context,
    input: &ReadChat,
    offset: u32,
    limit: u32,
) -> Result<HistoryWindow, String> {
    let Json(view) = crate::reads::chat_page(
        State(context.app.clone()),
        Extension(context.identity.clone()),
        None,
        context.asking.clone(),
        Ok(Json(ChatPage {
            chat_id: input.chat_id.clone(),
            offset,
            limit,
            node_id: chat_node(context, input).to_owned(),
        })),
    )
    .await
    .map_err(read_error)?;
    Ok(view)
}

fn chat_node<'a>(context: &'a Context, input: &'a ReadChat) -> &'a str {
    input
        .node
        .as_deref()
        .filter(|node| !node.is_empty())
        .unwrap_or(&context.identity.node_id)
}

/// Where in a chat the first message of a day sits.
async fn first_of_day(
    context: &Context,
    reader: &Reader,
    input: &ReadChat,
    day: &str,
) -> Result<u32, String> {
    let found = history(
        context,
        input.node.clone().filter(|node| !node.is_empty()),
        history_query::Request {
            target: Target::Messages,
            filter: history_query::Filter {
                chat: Some(input.chat_id.clone()),
                since: Some(reader.day(day)? * 1000),
                ..Default::default()
            },
            group_by: None,
            order: Some(Order::CreatedAt),
            descending: false,
            limit: 1,
        },
    )
    .await?;
    found["rows"]
        .as_array()
        .and_then(|rows| rows.first())
        .and_then(|row| row["ordinal"].as_u64())
        .and_then(|ordinal| u32::try_from(ordinal).ok())
        .ok_or_else(|| format!("This chat has no messages on or after {}.", day.trim()))
}

/// The lines that fit in one answer, and the position of the first one that
/// did not. What does not fit is dropped from the far end: the start when
/// reading the end of a chat, otherwise the end.
fn fit(mut lines: Vec<(i64, String)>, from_end: bool) -> (Vec<(i64, String)>, Option<i64>) {
    let budget = MAX_RESULT - 600;
    let mut size = 0;
    let mut dropped = None;
    if from_end {
        let mut kept = Vec::new();
        for (ordinal, text) in lines.into_iter().rev() {
            size += text.chars().count() + 1;
            if size > budget {
                dropped = Some(ordinal);
                break;
            }
            kept.push((ordinal, text));
        }
        kept.reverse();
        lines = kept;
    } else if let Some(cut) = lines.iter().position(|(_, text)| {
        size += text.chars().count() + 1;
        size > budget
    }) {
        dropped = Some(lines[cut].0);
        lines.truncate(cut);
    }
    (lines, dropped)
}

pub(super) async fn read_chat(
    context: &Context,
    reader: &mut Reader,
    arguments: &str,
) -> Result<String, String> {
    let input: ReadChat = parse(arguments)?;
    let first = page(context, &input, 0, 1).await?;
    if first.messages.is_empty() {
        return Ok("There is no chat with this ID here, or it has no messages. Say so; do not describe it or link it.".to_owned());
    }
    let total = first
        .chat
        .as_ref()
        .and_then(|chat| u32::try_from(chat.message_count).ok());
    reader.saw_chat(chat_node(context, &input), &input.chat_id);
    if input.outline {
        return outline(context, reader, &input, total).await;
    }
    let start = if let Some(day) = given(input.on.clone()) {
        first_of_day(context, reader, &input, &day).await?
    } else if input.from_end {
        total.map_or(input.offset, |total| total.saturating_sub(PAGE))
    } else {
        input.offset
    };
    let view = page(context, &input, start, PAGE).await?;
    if view.messages.is_empty() {
        return Ok(match total {
            Some(total) => {
                format!("This chat has {total} messages; there is none at position {start}.")
            }
            None => format!("There is no message at position {start}."),
        });
    }
    let lines: Vec<(i64, String)> = view
        .messages
        .iter()
        .filter_map(|message| {
            let (who, content) = said(message)?;
            let when = message
                .created_at
                .map_or_else(String::new, |time| format!(" {}", reader.time(time)));
            Some((
                message.ordinal,
                format!(
                    "[{}] {who}{when}: {}",
                    message.ordinal,
                    ends(&content, MAX_MESSAGE * 2 / 3, MAX_MESSAGE / 3)
                ),
            ))
        })
        .collect();
    let last = view.messages.last().map_or(0, |message| message.ordinal);
    let (lines, dropped) = fit(lines, input.from_end);
    let mut shown = match total {
        Some(total) => format!("This chat has {total} messages, numbered from 0. "),
        None => String::new(),
    };
    let _ = writeln!(
        shown,
        "Dialogue from position {start} to {} follows; tool activity is left out.",
        dropped
            .filter(|_| !input.from_end)
            .map_or(last, |cut| cut - 1),
    );
    if input.from_end
        && let Some(cut) = dropped
    {
        let _ = writeln!(
            shown,
            "It starts after position {cut}; earlier messages did not fit."
        );
    }
    if lines.is_empty() {
        shown.push_str("(Only tool activity here, no dialogue.)\n");
    }
    for (ordinal, text) in &lines {
        if let Some(message) = view
            .messages
            .iter()
            .find(|message| message.ordinal == *ordinal)
        {
            reader.saw(
                chat_node(context, &input),
                &input.chat_id,
                Some(*ordinal),
                &message.id,
            );
        }
        let _ = writeln!(shown, "{text}");
    }
    let next = dropped.filter(|_| !input.from_end).unwrap_or(last + 1);
    if total.is_none_or(|total| next < i64::from(total)) && !input.from_end {
        let _ = writeln!(shown, "The chat goes on: read on with offset={next}.");
    } else if !input.from_end || dropped.is_none() {
        shown.push_str("That is the end of the chat.\n");
    }
    Ok(shown)
}

/// What the reader wrote across a long stretch of a chat, shortened: enough
/// to see what it was about and where to read.
async fn outline(
    context: &Context,
    reader: &mut Reader,
    input: &ReadChat,
    total: Option<u32>,
) -> Result<String, String> {
    let mut shown = match total {
        Some(total) => format!("This chat has {total} messages, numbered from 0. "),
        None => String::new(),
    };
    let _ = writeln!(
        shown,
        "What the reader wrote from position {} on, shortened; read a part in full with read_chat and offset.",
        input.offset
    );
    let mut offset = input.offset;
    let mut ended = false;
    let mut full = false;
    while offset < input.offset.saturating_add(OUTLINE) && !full {
        let view = page(context, input, offset, 500).await?;
        if view.messages.is_empty() {
            ended = true;
            break;
        }
        for message in &view.messages {
            let Some(("reader", content)) = said(message) else {
                continue;
            };
            let when = message
                .created_at
                .map_or_else(String::new, |time| format!(" {}", reader.time(time)));
            let entry = format!(
                "[{}]{when}: {}",
                message.ordinal,
                ends(
                    &line(&content, 4_000),
                    MAX_OUTLINED * 2 / 3,
                    MAX_OUTLINED / 3
                )
            );
            if shown.chars().count() + entry.chars().count() > MAX_RESULT - 400 {
                full = true;
                offset = u32::try_from(message.ordinal).unwrap_or(offset);
                break;
            }
            reader.saw(
                chat_node(context, input),
                &input.chat_id,
                Some(message.ordinal),
                &message.id,
            );
            let _ = writeln!(shown, "{entry}");
        }
        if !full {
            offset = offset.saturating_add(u32::try_from(view.messages.len()).unwrap_or(500));
            ended = view.messages.len() < 500;
            if ended {
                break;
            }
        }
    }
    if ended || total.is_some_and(|total| offset >= total) {
        shown.push_str("That is the end of the chat.\n");
    } else {
        let _ = writeln!(
            shown,
            "The outline stops at position {offset}; continue it with outline=true and offset={offset}."
        );
    }
    Ok(shown)
}

pub(super) async fn read_message(
    context: &Context,
    reader: &mut Reader,
    arguments: &str,
) -> Result<String, String> {
    let input: ReadMessage = parse(arguments)?;
    let owner = reader
        .message_owner(&input.message_id)
        .unwrap_or(&context.identity.node_id)
        .to_owned();
    let Json(view) = crate::reads::view(
        State(context.app.clone()),
        Extension(context.identity.clone()),
        None,
        context.asking.clone(),
        Ok(Json(View {
            node_id: owner.clone(),
            id: input.message_id.clone(),
            context: input.context.unwrap_or(3).min(10),
            content: MessageContent::Canonical,
        })),
    )
    .await
    .map_err(read_error)?;
    let chat = view
        .chat
        .ok_or_else(|| "This message could not be found.".to_owned())?;
    let mut shown = format!(
        "In chat_id={} on machine {owner}, which has {} messages:\n",
        chat.chat_id, chat.message_count
    );
    for message in &view.messages {
        let wanted = message.id == input.message_id;
        let (who, content) = if wanted {
            (
                speaker(message.role.as_str()),
                Policy::ON.text(message.content.trim()),
            )
        } else if let Some(dialogue) = said(message) {
            dialogue
        } else {
            continue;
        };
        if content.is_empty() {
            continue;
        }
        let entry = format!(
            "[{}] {who} {}{}: {}",
            message.ordinal,
            reader.optional_time(message.created_at),
            if wanted {
                " (the message asked for)"
            } else {
                ""
            },
            if wanted {
                ends(&content, 6_000, 3_000)
            } else {
                ends(&content, 800, 400)
            },
        );
        if shown.chars().count() + entry.chars().count() + 1 <= MAX_RESULT {
            reader.saw(&owner, &chat.chat_id, Some(message.ordinal), &message.id);
            let _ = writeln!(shown, "{entry}");
        }
    }
    Ok(shown)
}
