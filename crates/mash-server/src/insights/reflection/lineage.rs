//! Count copied fork/resume prompts once, without equating separately typed text.
use super::{
    Result, Work,
    history::{ChatKey, MessageKey, Prompt},
};
use crate::insights::analysis::topics::Error;
use mash_protocol::analytics::Message;
use std::{
    cmp::Reverse,
    collections::{BTreeMap, BTreeSet},
};

pub(super) struct Lineage<'a> {
    pub roots: BTreeMap<ChatKey<'a>, ChatKey<'a>>,
    pub copies: BTreeSet<MessageKey<'a>>,
}

impl Lineage<'_> {
    pub fn is_copy(&self, message: &Message) -> bool {
        self.copies.contains(&(
            message.source_id.as_str(),
            message.chat_id.as_str(),
            message.id.as_str(),
        ))
    }

    pub fn root<'a>(&'a self, message: &'a Message) -> ChatKey<'a> {
        let key = chat_key(message);
        self.roots.get(&key).copied().unwrap_or(key)
    }
}

/// The caller reserves its retained canonical history before this workspace.
/// First occurrence means most prompts, then chat key, at one exact millisecond.
pub(super) fn build<'a>(prompts: &[Prompt<'a>], work: &Work<'_>) -> Result<Lineage<'a>> {
    work.check()?;
    work.allocation(prompts.len().checked_mul(512).ok_or(Error::Budget)?)?;
    let mut sizes = BTreeMap::new();
    for prompt in prompts {
        work.check()?;
        *sizes.entry(chat_key(prompt.message.row)).or_insert(0_usize) += 1;
    }
    // Ordered insertion gives cancellation a boundary between every item,
    // unlike a monolithic sort. The index preserves stable input-order ties.
    let mut ordered = BTreeMap::new();
    for (index, prompt) in prompts.iter().enumerate() {
        work.check()?;
        let row = prompt.message.row;
        let key = chat_key(row);
        ordered.insert(
            (
                row.created_at.unwrap_or(0),
                Reverse(sizes[&key]),
                key,
                row.ordinal,
                index,
            ),
            prompt,
        );
    }
    let mut first = BTreeMap::new();
    let mut parent = BTreeMap::new();
    let mut copies = BTreeSet::new();
    for prompt in ordered.into_values() {
        work.check()?;
        let message = prompt.message.row;
        let key = chat_key(message);
        let fingerprint = (message.created_at.unwrap_or(0), prompt.text.as_str());
        let original = *first.entry(fingerprint).or_insert(key);
        if original != key {
            copies.insert((key.0, key.1, message.id.as_str()));
            let original = find(&mut parent, original, work)?;
            let current = find(&mut parent, key, work)?;
            parent.insert(original.max(current), original.min(current));
        }
    }
    let mut keys = Vec::new();
    keys.try_reserve_exact(parent.len())
        .map_err(|_| Error::Budget)?;
    keys.extend(parent.keys().copied());
    for key in keys {
        work.check()?;
        let root = find(&mut parent, key, work)?;
        parent.insert(key, root);
    }
    Ok(Lineage {
        roots: parent,
        copies,
    })
}

fn chat_key(message: &Message) -> ChatKey<'_> {
    (message.source_id.as_str(), message.chat_id.as_str())
}

fn find<'a>(
    parent: &mut BTreeMap<ChatKey<'a>, ChatKey<'a>>,
    mut key: ChatKey<'a>,
    work: &Work<'_>,
) -> Result<ChatKey<'a>> {
    loop {
        work.check()?;
        let above = parent.get(&key).copied().unwrap_or(key);
        if above == key {
            return Ok(key);
        }
        let grandparent = parent.get(&above).copied().unwrap_or(above);
        parent.insert(key, grandparent);
        key = above;
    }
}
