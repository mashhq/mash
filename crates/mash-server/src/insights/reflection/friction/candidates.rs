//! Stable chat/ordinal order, prior masked assistant suffix and exact input digest.
use super::super::{facts::Core, history::PeriodHistory};
use super::{Candidate, Found, Result, Work};
use mash_model::{chat_start::StartMode, role::Role};
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, BTreeSet},
    io::{self, Write},
};

pub(super) fn prefix(text: &str, count: usize) -> &str {
    let end = text
        .char_indices()
        .nth(count)
        .map_or(text.len(), |(index, _)| index);
    &text[..end]
}
fn suffix(text: &str, count: usize) -> &str {
    let start = text
        .char_indices()
        .rev()
        .take(count)
        .last()
        .map_or(text.len(), |(index, _)| index);
    &text[start..]
}

struct Hash<'a, 'b> {
    digest: Sha256,
    work: &'a Work<'b>,
    stopped: Option<super::super::Error>,
}
impl Write for Hash<'_, '_> {
    fn write(&mut self, data: &[u8]) -> io::Result<usize> {
        if let Err(error) = self.work.check() {
            self.stopped = Some(error.into());
            return Err(io::Error::other("candidate input hashing stopped"));
        }
        self.digest.update(data);
        Ok(data.len())
    }
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}
fn input(agent: &str, person: &str, work: &Work<'_>) -> Result<String> {
    let mut hash = Hash {
        digest: Sha256::new(),
        work,
        stopped: None,
    };
    if serde_json::to_writer(&mut hash, &[agent, person]).is_err() {
        return Err(hash.stopped.unwrap_or(super::super::Error::InvalidDataset(
            "invalid candidate input",
        )));
    }
    Ok(super::super::hex(&hash.digest.finalize()))
}

/// A caller already holding `Pushback` reserves `input_bytes` before this phase.
pub(in super::super) fn candidates<'h, 'd>(
    history: &'h PeriodHistory<'d>,
    core: &'h Core<'d>,
    work: &Work<'_>,
) -> Result<Found<'h, 'd>> {
    let base = history
        .retained_bytes(work)?
        .checked_add(core.retained_bytes)
        .and_then(|n| n.checked_add(size_of::<Core<'_>>()))
        .ok_or(super::super::topics::Error::Budget)?;
    let mut size = super::super::context_size::Size::new(base, work)?;
    size.add(
        history
            .messages
            .len()
            .checked_mul(512)
            .ok_or(super::super::topics::Error::Budget)?,
    )?;
    size.add(
        history
            .prompts
            .len()
            .checked_mul(1024)
            .ok_or(super::super::topics::Error::Budget)?,
    )?;
    size.add(32 * 1024)?;
    let mut replies = BTreeMap::new();
    for ((source, chat, _), message) in &history.messages {
        work.check()?;
        if message.row.role == Role::Assistant {
            replies.insert(
                (*source, *chat, message.row.ordinal, message.content),
                message.content,
            );
        }
    }
    let mut ordered = BTreeMap::new();
    for (index, prompt) in history.prompts.iter().enumerate() {
        work.check()?;
        let row = prompt.message.row;
        let key = (row.source_id.as_str(), row.chat_id.as_str());
        if history
            .chats
            .get(&key)
            .is_some_and(|chat| chat.started != StartMode::Headless)
        {
            ordered.insert((key.0, key.1, row.ordinal, index), prompt);
        }
    }
    let mut seen = BTreeSet::new();
    let mut items = Vec::new();
    items
        .try_reserve_exact(ordered.len())
        .map_err(|_| super::super::topics::Error::Budget)?;
    for ((source, chat, ordinal, _), prompt) in ordered {
        work.check()?;
        let opening = seen.insert((source, chat));
        if opening
            || core.lineage.is_copy(prompt.message.row)
            || prompt.text.starts_with(['[', '<', '/'])
        {
            continue;
        }
        let previous = replies.range(..(source, chat, ordinal, "")).next_back();
        let said = match previous {
            Some(((s, c, _, _), text)) if *s == source && *c == chat => *text,
            _ => "",
        };
        let agent_said = suffix(said, 300);
        let person_wrote = prefix(&prompt.text, 600);
        items.push(Candidate {
            prompt,
            agent_said,
            person_wrote,
            input: input(agent_said, person_wrote, work)?,
        });
    }
    let found = Found {
        items,
        history,
        core,
    };
    work.allocation(
        base.checked_add(found.retained_bytes(work)?)
            .ok_or(super::super::topics::Error::Budget)?,
    )?;
    Ok(found)
}
