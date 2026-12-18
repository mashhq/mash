//! Source/chat identity and 13-message windows with 6000-scalar excerpts.
use super::{
    Dialogue, LookupResult, MAX_MESSAGES, MAX_TEXT, Ordered, Result, Work, reflection,
    response_bytes,
};
use mash_model::role::Role;
use mash_protocol::insights::document_sections::Excerpt;

pub(super) fn empty(work: &Work<'_>) -> Result<LookupResult> {
    work.allocation(size_of::<LookupResult>().saturating_add(MAX_MESSAGES * size_of::<Excerpt>()))?;
    let mut messages = Vec::new();
    messages
        .try_reserve_exact(MAX_MESSAGES)
        .map_err(|_| reflection::topics::Error::Budget)?;
    Ok(LookupResult {
        messages,
        more: false,
    })
}

fn copy(text: &str) -> Result<String> {
    let mut output = String::new();
    output
        .try_reserve_exact(text.len())
        .map_err(|_| reflection::topics::Error::Budget)?;
    output.push_str(text);
    Ok(output)
}

pub(super) fn append(
    answer: &mut LookupResult,
    message: &Dialogue<'_>,
    anchor: usize,
    work: &Work<'_>,
) -> Result<()> {
    let start = anchor.saturating_sub(MAX_TEXT / 2);
    let end = start.saturating_add(MAX_TEXT);
    let mut left = message.content.len();
    let mut right = message.content.len();
    for (index, (byte, _)) in message.content.char_indices().enumerate() {
        if index % 1024 == 0 {
            work.check()?;
        }
        if index == start {
            left = byte;
        }
        if index == end {
            right = byte;
            break;
        }
    }
    let text = &message.content[left..right];
    let row = message.row;
    work.allocation(
        response_bytes(answer, work)?
            .saturating_add(size_of::<Excerpt>())
            .saturating_add(row.source_id.len())
            .saturating_add(row.chat_id.len())
            .saturating_add(row.id.len())
            .saturating_add(text.len()),
    )?;
    let excerpt = Excerpt {
        source_id: copy(&row.source_id)?,
        chat_id: copy(&row.chat_id)?,
        message_id: copy(&row.id)?,
        role: if row.role == Role::User {
            Role::User
        } else {
            Role::Assistant
        },
        text: copy(text)?,
        clipped: text.len() < message.content.len(),
    };
    answer.messages.push(excerpt);
    work.allocation(response_bytes(answer, work)?)?;
    Ok(())
}

pub(super) fn read(
    rows: &Ordered<'_, '_>,
    source: &str,
    chat: &str,
    anchor: Option<&str>,
    work: &Work<'_>,
) -> Result<LookupResult> {
    let mut count = 0usize;
    let mut position = None;
    for message in rows.values() {
        work.check()?;
        if message.row.source_id == source && message.row.chat_id == chat {
            if anchor == Some(message.row.id.as_str()) {
                position = Some(count);
            }
            count += 1;
        }
    }
    let mut answer = empty(work)?;
    if anchor.is_some() && position.is_none() {
        return Ok(answer);
    }
    let start = position.unwrap_or(0).saturating_sub(MAX_MESSAGES / 2);
    answer.more = start > 0 || count > start.saturating_add(MAX_MESSAGES);
    let mut index = 0usize;
    for message in rows.values() {
        work.check()?;
        if message.row.source_id != source || message.row.chat_id != chat {
            continue;
        }
        if index >= start {
            if answer.messages.len() == MAX_MESSAGES {
                break;
            }
            append(&mut answer, message, 0, work)?;
        }
        index += 1;
    }
    Ok(answer)
}
