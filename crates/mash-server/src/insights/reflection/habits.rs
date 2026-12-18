//! Repeated instructions are application facts, not model-generated judgments.
mod lines;
mod similar;
#[cfg(test)]
mod tests;

use super::{
    Result, Work,
    facts::Core,
    history::{ChatKey, PeriodHistory},
};
use crate::insights::analysis::topics::Error;
use mash_model::chat_start::StartMode;
use mash_protocol::{
    analytics::Message,
    insights::reflection::{MessageRef, RepeatedInstruction, SimilarInstruction},
};
use std::{
    cmp::Reverse,
    collections::{BTreeMap, BTreeSet},
};

struct Line<'a> {
    key: String,
    text: &'a str,
    root: ChatKey<'a>,
    message: &'a Message,
}

pub(super) fn build(
    history: &PeriodHistory<'_>,
    core: &Core<'_>,
    work: &Work<'_>,
) -> Result<(Vec<RepeatedInstruction>, Vec<SimilarInstruction>)> {
    let remaining = admit(history, core, work)?;
    let mut ordered = BTreeMap::new();
    for (index, prompt) in history.prompts.iter().enumerate() {
        remaining.check()?;
        let row = prompt.message.row;
        let key = (row.source_id.as_str(), row.chat_id.as_str());
        if history.chats[&key].started == StartMode::Headless || core.lineage.is_copy(row) {
            continue;
        }
        ordered.insert(
            (
                row.created_at.unwrap_or(0),
                row.source_id.as_str(),
                row.id.as_str(),
                index,
            ),
            prompt,
        );
    }
    let mut found = Vec::new();
    for prompt in ordered.into_values() {
        remaining.check()?;
        let mut seen = BTreeSet::new();
        lines::visit(&prompt.text, &remaining, |text| {
            let key = lines::normalized(text, &remaining)?;
            if seen.insert(key.clone()) {
                found.try_reserve(1).map_err(|_| Error::Budget)?;
                found.push(Line {
                    key,
                    text,
                    root: core.lineage.root(prompt.message.row),
                    message: prompt.message.row,
                });
            }
            Ok(())
        })?;
    }
    Ok((
        repeated(&found, &remaining)?,
        similar::build(&found, &remaining)?,
    ))
}

fn admit<'a>(history: &PeriodHistory<'_>, core: &Core<'_>, work: &Work<'a>) -> Result<Work<'a>> {
    let mut retained = history
        .retained_bytes(work)?
        .checked_add(core.retained_bytes)
        .and_then(|n| n.checked_add(size_of::<Core<'_>>()))
        .ok_or(Error::Budget)?;
    retained = retained.checked_add(64 * 1024).ok_or(Error::Budget)?;
    let mut identity = 0;
    for prompt in &history.prompts {
        work.check()?;
        let row = prompt.message.row;
        let bytes = row
            .source_id
            .capacity()
            .checked_add(row.chat_id.capacity())
            .and_then(|n| n.checked_add(row.id.capacity()))
            .ok_or(Error::Budget)?;
        identity = identity.max(bytes);
        // Dry selection allocates nothing. Charge only actual candidate lines,
        // not long pastes, for simultaneous strings, sets, indexes and groups.
        lines::visit(&prompt.text, work, |text| {
            retained = retained
                .checked_add(1024)
                .and_then(|n| n.checked_add(text.len().checked_mul(64)?))
                .ok_or(Error::Budget)?;
            work.allocation(retained)?;
            Ok(())
        })?;
    }
    retained = retained
        .checked_add(identity.checked_mul(160).ok_or(Error::Budget)?)
        .ok_or(Error::Budget)?;
    work.allocation(retained)?;
    let occupied = history
        .retained_bytes(work)?
        .checked_add(core.retained_bytes)
        .and_then(|n| n.checked_add(size_of::<Core<'_>>()))
        .ok_or(Error::Budget)?;
    Ok(Work {
        deadline: work.deadline,
        cancelled: work.cancelled,
        max_bytes: work.max_bytes.checked_sub(occupied).ok_or(Error::Budget)?,
    })
}

fn reference(message: &Message) -> MessageRef {
    MessageRef {
        source_id: message.source_id.clone(),
        chat_id: message.chat_id.clone(),
        message_id: message.id.clone(),
    }
}

fn repeated(found: &[Line<'_>], work: &Work<'_>) -> Result<Vec<RepeatedInstruction>> {
    struct Group<'a> {
        text: &'a str,
        roots: BTreeSet<ChatKey<'a>>,
        messages: Vec<&'a Message>,
        times: u64,
    }
    let mut groups = BTreeMap::<&str, Group<'_>>::new();
    for line in found {
        work.check()?;
        let group = groups.entry(&line.key).or_insert_with(|| Group {
            text: line.text,
            roots: BTreeSet::new(),
            messages: Vec::new(),
            times: 0,
        });
        group.times += 1;
        if group.roots.insert(line.root) && group.messages.len() < 8 {
            group.messages.push(line.message);
        }
    }
    let mut ranked = BTreeMap::new();
    for (key, group) in groups {
        work.check()?;
        if group.roots.len() >= 3 {
            ranked.insert(
                (Reverse(group.roots.len()), Reverse(group.times), key),
                group,
            );
        }
    }
    let mut output = Vec::new();
    output
        .try_reserve_exact(ranked.len().min(10))
        .map_err(|_| Error::Budget)?;
    for group in ranked.into_values().take(10) {
        work.check()?;
        output.push(RepeatedInstruction {
            text: group.text.to_owned(),
            chats: group.roots.len() as u64,
            times: group.times,
            messages: group.messages.into_iter().map(reference).collect(),
        });
    }
    Ok(output)
}
