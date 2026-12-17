//! Select references and projected dialogue without reading any canonical store.
use super::{Failure, Key, Message, Result, Work, python};
use mash_protocol::{
    analytics::{Chat, Dataset},
    insights::analysis::{Options, Text, Unit},
};
use std::collections::{BTreeMap, BTreeSet};

type Chats<'a> = BTreeMap<(&'a str, &'a str), &'a Chat>;
type Messages<'a> = BTreeMap<Key<'a>, Vec<Message<'a>>>;
pub(super) struct Corpus<'a> {
    pub(super) chats: Chats<'a>,
    pub(super) messages: Messages<'a>,
    pub(super) selected_units: u64,
    pub(super) subagent_excluded_units: u64,
    pub(super) unknown_time_messages: u64,
    pub(super) selected_messages: u64,
}

#[expect(
    clippy::cast_precision_loss,
    reason = "released Python datetime.timestamp computes float seconds before millisecond comparison"
)]
pub(crate) fn bound(value: Option<&str>) -> Result<Option<f64>> {
    value
        .map(|value| {
            crate::insights::dates::parse(value)
                .map(|stamp| {
                    // Convert the signed whole/fractional seconds separately:
                    // casting a year1/year9999 microsecond count rounds too soon.
                    let micros = stamp.instant();
                    ((micros / 1_000_000) as f64 + (micros % 1_000_000) as f64 / 1_000_000.0)
                        * 1000.0
                })
                .ok_or(Failure::InvalidOptions(
                    "analysis dates require aware ISO datetimes",
                ))
        })
        .transpose()
}

fn exporter(chat: &Chat) -> Option<&str> {
    if chat.agent != mash_model::provider::Provider::Custom {
        return None;
    }
    chat.id
        .strip_prefix("custom:")?
        .split_once(':')
        .map(|(name, _)| name)
}

fn chat_matches(chat: &Chat, options: &Options) -> bool {
    let scope = &options.selection;
    scope
        .sources
        .as_ref()
        .is_none_or(|values| values.contains(&chat.source_id))
        && scope.projects.as_ref().is_none_or(|values| {
            chat.project
                .as_ref()
                .is_some_and(|project| values.contains(project))
        })
        && scope
            .agents
            .as_ref()
            .is_none_or(|values| values.contains(&chat.agent))
        && scope.exporters.as_ref().is_none_or(|values| {
            exporter(chat).is_some_and(|name| values.iter().any(|value| value == name))
        })
}

fn identities<'a>(
    data: &'a Dataset,
    options: &Options,
    work: &Work<'_>,
) -> Result<(Chats<'a>, Messages<'a>)> {
    let chats: BTreeMap<_, _> = data
        .chats
        .iter()
        .map(|chat| ((chat.source_id.as_str(), chat.id.as_str()), chat))
        .collect();
    let turns: BTreeSet<_> = data
        .turns
        .iter()
        .map(|turn| {
            (
                turn.source_id.as_str(),
                turn.chat_id.as_str(),
                turn.id.as_str(),
            )
        })
        .collect();
    let scope = &options.selection;
    if scope.chats.as_ref().is_some_and(|refs| {
        refs.iter()
            .any(|r| !chats.contains_key(&(r.source_id.as_str(), r.chat_id.as_str())))
    }) || scope.turns.as_ref().is_some_and(|refs| {
        refs.iter().any(|r| {
            !turns.contains(&(r.source_id.as_str(), r.chat_id.as_str(), r.turn_id.as_str()))
        })
    }) || scope.sources.as_ref().is_some_and(|sources| {
        sources
            .iter()
            .any(|id| !data.sources.iter().any(|source| source.id == *id))
    }) {
        return Err(Failure::UnknownSelection);
    }
    let selected_chats: Option<BTreeSet<_>> = scope.chats.as_ref().map(|refs| {
        refs.iter()
            .map(|r| (r.source_id.as_str(), r.chat_id.as_str()))
            .collect()
    });
    let selected_turns: Option<BTreeSet<_>> = scope.turns.as_ref().map(|refs| {
        refs.iter()
            .map(|r| (r.source_id.as_str(), r.chat_id.as_str(), r.turn_id.as_str()))
            .collect()
    });
    let mut chosen = BTreeSet::new();
    for (key, chat) in &chats {
        work.check()?;
        if selected_chats
            .as_ref()
            .is_none_or(|refs| refs.contains(key))
            && chat_matches(chat, options)
        {
            chosen.insert(*key);
        }
    }
    let mut messages: BTreeMap<Key<'a>, Vec<Message<'a>>> = BTreeMap::new();
    match options.unit {
        Unit::Chat => {
            for (source, chat) in &chosen {
                messages.insert((*source, *chat, None), Vec::new());
            }
        }
        Unit::Turn => {
            for (source, chat, turn) in &turns {
                work.check()?;
                if chosen.contains(&(*source, *chat))
                    && selected_turns
                        .as_ref()
                        .is_none_or(|refs| refs.contains(&(*source, *chat, *turn)))
                {
                    messages.insert((*source, *chat, Some(*turn)), Vec::new());
                }
            }
        }
    }
    Ok((chats, messages))
}

#[expect(
    clippy::cast_precision_loss,
    reason = "released Python compares integer milliseconds to bounded float date limits; all representable date limits are below2^53 milliseconds"
)]
pub(super) fn select<'a>(
    data: &'a Dataset,
    options: &Options,
    work: &Work<'_>,
) -> Result<Corpus<'a>> {
    let (chats, mut messages) = identities(data, options, work)?;
    let scope = &options.selection;
    let start = bound(scope.start.as_deref())?;
    let end = bound(scope.end.as_deref())?;
    let dated = start.is_some() || end.is_some();
    let mut unknown_time_messages = 0;
    for row in &data.messages {
        work.check()?;
        let key = (
            row.source_id.as_str(),
            row.chat_id.as_str(),
            if options.unit == Unit::Turn {
                row.turn_id.as_deref()
            } else {
                None
            },
        );
        let Some(items) = messages.get_mut(&key) else {
            continue;
        };
        if !matches!(
            row.role,
            mash_model::role::Role::User | mash_model::role::Role::Assistant
        ) || (matches!(options.text, Text::User) && row.role != mash_model::role::Role::User)
        {
            continue;
        }
        let content = row.dialogue_text.as_deref().unwrap_or(&row.content);
        if row.dialogue_text.as_ref().is_some_and(String::is_empty) {
            continue;
        }
        if dated {
            let Some(created) = row.created_at else {
                unknown_time_messages += 1;
                continue;
            };
            if start.is_some_and(|start| (created as f64) < start)
                || end.is_some_and(|end| created as f64 >= end)
            {
                continue;
            }
        }
        items.push(Message { row, content });
    }
    if dated {
        messages.retain(|_, items| !items.is_empty());
    }
    let selected_units = messages.len() as u64;
    if scope.exclude_subagents || options.controls.exclude_subagents {
        messages.retain(|key, _| !chats[&(key.0, key.1)].is_subagent);
    }
    let subagent_excluded_units = selected_units - messages.len() as u64;
    let selected_messages = messages.values().map(|rows| rows.len() as u64).sum();
    Ok(Corpus {
        chats,
        messages,
        selected_units,
        subagent_excluded_units,
        unknown_time_messages,
        selected_messages,
    })
}

pub(super) fn eligible(rows: &[Message<'_>]) -> bool {
    rows.iter().any(|message| !python::blank(message.content))
}

pub(super) fn contents(rows: &[Message<'_>]) -> String {
    let mut sorted: Vec<_> = rows.iter().collect();
    sorted.sort_by_key(|message| message.row.ordinal);
    sorted
        .into_iter()
        .map(|message| message.content)
        .collect::<Vec<_>>()
        .join("\n")
}
