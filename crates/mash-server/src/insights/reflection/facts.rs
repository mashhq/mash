//! Measured reflection counts; caller-owned history remains the authority.
mod assemble;
#[cfg(test)]
mod assembly_tests;
mod budgets;
mod chats;
mod labels;
mod numbers;
mod projects;
mod shares;
#[cfg(test)]
mod tests;
pub(super) use assemble::{Inputs, build};
pub(super) use labels::repository_of;

use super::{
    Error, Result, Work,
    history::{ChatKey, PeriodHistory},
    lineage::{self, Lineage},
};
use crate::insights::analysis::topics::Error as WorkError;
use mash_protocol::insights::reflection::Numbers;
use std::{
    cmp::Reverse,
    collections::{BTreeMap, BTreeSet},
};

pub(super) struct Core<'a> {
    pub lineage: Lineage<'a>,
    pub own: BTreeMap<ChatKey<'a>, usize>,
    pub listed: Vec<ChatKey<'a>>,
    pub repositories: BTreeMap<ChatKey<'a>, Option<String>>,
    pub numbers: Numbers,
    /// Conservative workspace retained alongside later fact components.
    pub retained_bytes: usize,
}

pub(super) fn prepare<'a>(history: &PeriodHistory<'a>, work: &Work<'_>) -> Result<Core<'a>> {
    work.check()?;
    let history_bytes = history.retained_bytes(work)?;
    let remaining = Work {
        deadline: work.deadline,
        cancelled: work.cancelled,
        max_bytes: work
            .max_bytes
            .checked_sub(history_bytes)
            .ok_or(WorkError::Budget)?,
    };
    let mut retained = history
        .prompts
        .len()
        .checked_mul(2048)
        .ok_or(WorkError::Budget)?;
    retained = retained
        .checked_add(
            history
                .chats
                .len()
                .checked_mul(1024)
                .ok_or(WorkError::Budget)?,
        )
        .ok_or(WorkError::Budget)?;
    for chat in history.chats.values() {
        work.check()?;
        let names = chat
            .project_key
            .as_ref()
            .map_or(0, String::capacity)
            .checked_add(chat.project_name.as_ref().map_or(0, String::capacity))
            .and_then(|n| n.checked_add(chat.repository.as_ref().map_or(0, String::capacity)))
            .and_then(|n| n.checked_add(chat.project.as_ref().map_or(0, String::capacity)))
            .ok_or(WorkError::Budget)?;
        retained = retained
            .checked_add(names.checked_mul(8).ok_or(WorkError::Budget)?)
            .ok_or(WorkError::Budget)?;
    }
    remaining.allocation(retained)?;
    let copied = lineage::build(&history.prompts, &remaining)?;
    let mut own = BTreeMap::new();
    let mut first = BTreeMap::new();
    let mut repositories = BTreeMap::new();
    for (&key, chat) in &history.chats {
        work.check()?;
        own.insert(key, 0_usize);
        repositories.insert(key, repository_of(history, chat, &remaining)?);
    }
    for prompt in &history.prompts {
        work.check()?;
        let message = prompt.message.row;
        let key = (message.source_id.as_str(), message.chat_id.as_str());
        first
            .entry(key)
            .and_modify(|time: &mut i64| *time = (*time).min(message.created_at.unwrap_or(0)))
            .or_insert(message.created_at.unwrap_or(0));
        if !copied.is_copy(message) {
            let count = own
                .get_mut(&key)
                .ok_or(Error::InvalidDataset("prompt chat is absent"))?;
            *count += 1;
        }
    }
    let mut ranked = BTreeSet::new();
    for &key in history.chats.keys() {
        work.check()?;
        ranked.insert((Reverse(own[&key]), first[&key], key));
    }
    let mut listed = Vec::new();
    listed
        .try_reserve_exact(history.chats.len().min(300))
        .map_err(|_| WorkError::Budget)?;
    for (_, _, key) in ranked.into_iter().take(300) {
        work.check()?;
        listed.push(key);
    }
    let numbers = numbers::measure(history, &copied, &remaining)?;
    Ok(Core {
        lineage: copied,
        own,
        listed,
        repositories,
        numbers,
        retained_bytes: retained,
    })
}
