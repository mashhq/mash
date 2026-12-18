//! A bounded dialogue sample; canonical masked text is only clipped, never rewritten.
mod order;
#[cfg(test)]
mod tests;

use super::{
    Result, Work,
    facts::Core,
    history::{ChatKey, Dialogue, PeriodHistory},
};
use crate::insights::analysis::topics::{Error, unicode};
use mash_model::{chat_start::StartMode as Started, role::Role as HistoryRole};
use mash_protocol::insights::reflection::{MessageRef, Role, SampleMessage};
use std::collections::BTreeMap;

const MAX_MESSAGES: usize = 60;
const MAX_CHARACTERS: usize = 600;
const MAX_TOTAL_CHARACTERS: usize = 30_000;
const FILLER: &str = "ok okay yes yep yeah sure please thanks thank you continue go ahead on proceed carry keep going do it that this sounds good great fine lgtm next step steps the with and then now same again";

pub(super) fn build(
    history: &PeriodHistory<'_>,
    core: &Core<'_>,
    work: &Work<'_>,
) -> Result<Vec<SampleMessage>> {
    let remaining = admit(history, core, work)?;
    let replies = replies(history, &remaining)?;
    let grouped = history.prompts_by_chat(&remaining)?;
    let listed = order::alternate(history, core, &remaining)?;
    let mut queues = Vec::new();
    queues
        .try_reserve_exact(listed.len())
        .map_err(|_| Error::Budget)?;
    for (offset, key) in listed.into_iter().enumerate() {
        remaining.check()?;
        queues.push((
            key,
            order::picks(&grouped[&key], &core.lineage, offset, &remaining)?,
        ));
    }
    let mut output = Vec::new();
    output
        .try_reserve_exact(MAX_MESSAGES)
        .map_err(|_| Error::Budget)?;
    let mut characters = 0;
    let mut depth = 0;
    loop {
        let mut found = false;
        for (key, queue) in &queues {
            remaining.check()?;
            let Some(prompt) = queue.get(depth) else {
                continue;
            };
            found = true;
            let pair = [
                Some(*prompt),
                replies.get(&(*key, prompt.row.ordinal)).copied(),
            ];
            for message in pair.into_iter().flatten() {
                remaining.check()?;
                if output.len() == MAX_MESSAGES {
                    return Ok(output);
                }
                let text: String = message.content.chars().take(MAX_CHARACTERS).collect();
                let count = text.chars().count();
                if characters + count > MAX_TOTAL_CHARACTERS {
                    return Ok(output);
                }
                characters += count;
                output.push(SampleMessage {
                    reference: MessageRef {
                        source_id: message.row.source_id.clone(),
                        chat_id: message.row.chat_id.clone(),
                        message_id: message.row.id.clone(),
                    },
                    role: if message.row.role == HistoryRole::User {
                        Role::User
                    } else {
                        Role::Assistant
                    },
                    truncated: text.len() < message.content.len(),
                    text,
                });
            }
        }
        if !found {
            return Ok(output);
        }
        depth += 1;
    }
}

fn admit<'a>(history: &PeriodHistory<'_>, core: &Core<'_>, work: &Work<'a>) -> Result<Work<'a>> {
    work.check()?;
    let occupied = history
        .retained_bytes(work)?
        .checked_add(core.retained_bytes)
        .and_then(|n| n.checked_add(size_of::<Core<'_>>()))
        .ok_or(Error::Budget)?;
    let remaining = Work {
        deadline: work.deadline,
        cancelled: work.cancelled,
        max_bytes: work.max_bytes.checked_sub(occupied).ok_or(Error::Budget)?,
    };
    let mut identity = 0;
    let mut longest = 0;
    for message in history.messages.values() {
        remaining.check()?;
        let row = message.row;
        let bytes = row
            .source_id
            .capacity()
            .checked_add(row.chat_id.capacity())
            .and_then(|n| n.checked_add(row.id.capacity()))
            .ok_or(Error::Budget)?;
        identity = identity.max(bytes);
        longest = longest.max(message.content.len());
    }
    let per_output = identity
        .checked_add(MAX_CHARACTERS * 4 + size_of::<SampleMessage>())
        .ok_or(Error::Budget)?;
    let scratch = history
        .messages
        .len()
        .checked_add(history.prompts.len())
        .and_then(|n| n.checked_mul(1024))
        .and_then(|n| n.checked_add(per_output.checked_mul(MAX_MESSAGES)?))
        .and_then(|n| n.checked_add(longest.checked_mul(8)?))
        .ok_or(Error::Budget)?;
    remaining.allocation(scratch)?;
    Ok(remaining)
}

fn substantive(text: &str, work: &Work<'_>) -> Result<bool> {
    let mut characters = 0;
    for (index, _) in text.chars().enumerate() {
        if index % 1024 == 0 {
            work.check()?;
        }
        characters += 1;
    }
    if characters < 20 {
        return Ok(false);
    }
    let folded = unicode::casefold(text, work)?;
    let mut words = 0;
    let mut all_filler = true;
    for word in folded
        .split(|ch| ch != '\'' && !unicode::word(ch))
        .filter(|word| !word.is_empty())
    {
        work.check()?;
        words += 1;
        all_filler &= FILLER.split_ascii_whitespace().any(|filler| filler == word);
    }
    Ok(words >= 4 && !all_filler)
}

fn replies<'a, 'h>(
    history: &'h PeriodHistory<'a>,
    work: &Work<'_>,
) -> Result<BTreeMap<(ChatKey<'a>, i64), &'h Dialogue<'a>>> {
    let mut ordered = BTreeMap::new();
    for (&(source, chat, id), message) in &history.messages {
        work.check()?;
        ordered.insert(((source, chat), message.row.ordinal, id), message);
    }
    let mut pending = Vec::new();
    pending
        .try_reserve_exact(history.prompts.len())
        .map_err(|_| Error::Budget)?;
    let mut current = None;
    let mut output = BTreeMap::new();
    for ((key, _, _), message) in ordered {
        work.check()?;
        if current != Some(key) {
            pending.clear();
            current = Some(key);
        }
        if message.row.role == HistoryRole::User {
            pending.push(message.row.ordinal);
        } else {
            for ordinal in pending.drain(..) {
                work.check()?;
                output.insert((key, ordinal), message);
            }
        }
    }
    Ok(output)
}
