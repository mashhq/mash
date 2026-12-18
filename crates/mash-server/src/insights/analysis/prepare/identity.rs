//! Referential checks before joining any supplied analytical rows.
use super::{Failure, Result, Work};
use mash_protocol::analytics::Dataset;
use std::collections::{BTreeMap, BTreeSet};

fn invalid(message: &'static str) -> Failure {
    Failure::InvalidDataset(message)
}

fn rows<'a>(
    records: impl Iterator<Item = (&'a str, &'a str)>,
    sources: &BTreeSet<&str>,
    work: &Work<'_>,
) -> Result<()> {
    let mut keys = BTreeSet::new();
    for (source, id) in records {
        work.check()?;
        if id.is_empty() || !sources.contains(source) {
            return Err(invalid("Invalid source or row identity."));
        }
        if !keys.insert((source, id)) {
            return Err(invalid("Duplicate row identity."));
        }
    }
    Ok(())
}

fn known_rows<'a>(data: &'a Dataset, work: &Work<'_>) -> Result<BTreeSet<&'a str>> {
    let sources: BTreeSet<_> = data
        .sources
        .iter()
        .map(|source| source.id.as_str())
        .collect();
    if sources.len() != data.sources.len() || sources.contains("") {
        return Err(invalid("Invalid or duplicate source identity."));
    }
    rows(
        data.chats
            .iter()
            .map(|v| (v.source_id.as_str(), v.id.as_str())),
        &sources,
        work,
    )?;
    rows(
        data.messages
            .iter()
            .map(|v| (v.source_id.as_str(), v.id.as_str())),
        &sources,
        work,
    )?;
    rows(
        data.turns
            .iter()
            .map(|v| (v.source_id.as_str(), v.id.as_str())),
        &sources,
        work,
    )?;
    rows(
        data.memories
            .iter()
            .map(|v| (v.source_id.as_str(), v.id.as_str())),
        &sources,
        work,
    )?;
    rows(
        data.tool_calls
            .iter()
            .map(|v| (v.source_id.as_str(), v.id.as_str())),
        &sources,
        work,
    )?;
    Ok(sources)
}

pub(in crate::insights) fn validate(data: &Dataset, work: &Work<'_>) -> Result<()> {
    let sources = known_rows(data, work)?;
    let chats: BTreeSet<_> = data
        .chats
        .iter()
        .map(|v| (v.source_id.as_str(), v.id.as_str()))
        .collect();
    for (source, chat) in data
        .messages
        .iter()
        .map(|v| (&v.source_id, &v.chat_id))
        .chain(data.turns.iter().map(|v| (&v.source_id, &v.chat_id)))
    {
        work.check()?;
        if chat.is_empty() || !chats.contains(&(source.as_str(), chat.as_str())) {
            return Err(invalid("Unknown or empty conversation identity."));
        }
    }
    let turns: BTreeMap<_, _> = data
        .turns
        .iter()
        .map(|v| ((v.source_id.as_str(), v.id.as_str()), v))
        .collect();
    let messages: BTreeMap<_, _> = data
        .messages
        .iter()
        .map(|v| ((v.source_id.as_str(), v.id.as_str()), v))
        .collect();
    let valid_turn = |source: &str, chat: &str, id: &str| {
        !id.is_empty()
            && turns
                .get(&(source, id))
                .is_some_and(|turn| turn.chat_id == chat)
    };
    let valid_message = |source: &str, chat: &str, id: &str| {
        !id.is_empty()
            && messages
                .get(&(source, id))
                .is_some_and(|message| message.chat_id == chat)
    };
    let mut ordinals = BTreeSet::new();
    for message in &data.messages {
        work.check()?;
        if !ordinals.insert((&message.source_id, &message.chat_id, message.ordinal)) {
            return Err(invalid("Duplicate message ordinal."));
        }
        if message
            .turn_id
            .as_deref()
            .is_some_and(|id| !valid_turn(&message.source_id, &message.chat_id, id))
        {
            return Err(invalid("Invalid message turn reference."));
        }
    }
    for tool in &data.tool_calls {
        work.check()?;
        if tool.chat_id.is_empty()
            || !chats.contains(&(tool.source_id.as_str(), tool.chat_id.as_str()))
        {
            return Err(invalid("Unknown or empty tool conversation."));
        }
        if tool.call_message_id.is_none() && tool.result_message_id.is_none() {
            return Err(invalid("Tool activity needs a message."));
        }
        for id in [&tool.call_message_id, &tool.result_message_id]
            .into_iter()
            .flatten()
        {
            if !valid_message(&tool.source_id, &tool.chat_id, id) {
                return Err(invalid("Invalid tool message."));
            }
        }
        if tool
            .turn_id
            .as_deref()
            .is_some_and(|id| !valid_turn(&tool.source_id, &tool.chat_id, id))
        {
            return Err(invalid("Invalid tool turn."));
        }
        if tool.duration_message_id.as_ref().is_some_and(|id| {
            Some(id) != tool.call_message_id.as_ref() && Some(id) != tool.result_message_id.as_ref()
        }) {
            return Err(invalid("Invalid tool duration evidence."));
        }
    }
    evidence(data, &sources, &messages, work)
}

type MessageIndex<'a> = BTreeMap<(&'a str, &'a str), &'a mash_protocol::analytics::Message>;

fn evidence(
    data: &Dataset,
    sources: &BTreeSet<&str>,
    messages: &MessageIndex<'_>,
    work: &Work<'_>,
) -> Result<()> {
    let memories: BTreeMap<_, _> = data
        .memories
        .iter()
        .map(|v| ((v.source_id.as_str(), v.id.as_str()), v))
        .collect();
    for evidence in &data.evidence {
        work.check()?;
        if !sources.contains(evidence.source_id.as_str())
            || evidence.record_id.is_empty()
            || evidence.chat_id.is_empty()
            || evidence.message_id.is_empty()
        {
            return Err(invalid("Invalid evidence source."));
        }
        if memories
            .get(&(evidence.source_id.as_str(), evidence.record_id.as_str()))
            .is_none_or(|memory| memory.revision != evidence.revision)
        {
            return Err(invalid("Invalid evidence memory revision."));
        }
        if messages
            .get(&(evidence.source_id.as_str(), evidence.message_id.as_str()))
            .is_none_or(|message| message.chat_id != evidence.chat_id)
        {
            return Err(invalid("Invalid evidence message reference."));
        }
    }
    Ok(())
}
