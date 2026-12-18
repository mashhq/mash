//! Project habits require enough chats a person began, including unknown starts.
use super::{ChatKey, Core, PeriodHistory, Result, Work, shares};
use crate::insights::analysis::topics::Error;
use mash_model::chat_start::StartMode;
use mash_protocol::insights::reflection::{Interruptions, Project, SignalCount};
use std::{cmp::Reverse, collections::BTreeMap};

pub(super) fn build(
    history: &PeriodHistory<'_>,
    core: &Core<'_>,
    interruptions: Option<&BTreeMap<ChatKey<'_>, u64>>,
    pushback: Option<&BTreeMap<ChatKey<'_>, usize>>,
    work: &Work<'_>,
) -> Result<Vec<Project>> {
    let mut groups = BTreeMap::<&str, Vec<ChatKey<'_>>>::new();
    for (&key, repository) in &core.repositories {
        work.check()?;
        if let Some(name) = repository {
            groups.entry(name).or_default().push(key);
        }
    }
    let mut ranked = BTreeMap::new();
    for (name, keys) in groups {
        work.check()?;
        let mut person_chats = 0;
        let mut prompts = 0_u64;
        let mut interrupted = Interruptions { count: 0, chats: 0 };
        let mut pushed = SignalCount::default();
        for key in &keys {
            work.check()?;
            if let Some(counts) = interruptions {
                let count = counts.get(key).copied().unwrap_or(0);
                interrupted.count = interrupted.count.checked_add(count).ok_or(Error::Budget)?;
                interrupted.chats += u64::from(count > 0);
            }
            if history.chats[key].started == StartMode::Headless {
                continue;
            }
            person_chats += 1;
            prompts = prompts
                .checked_add(core.own[key] as u64)
                .ok_or(Error::Budget)?;
            if let Some(counts) = pushback {
                let count = counts.get(key).copied().unwrap_or(0) as u64;
                pushed.prompts = pushed.prompts.checked_add(count).ok_or(Error::Budget)?;
                pushed.chats += u64::from(count > 0);
            }
        }
        if person_chats < 8 {
            continue;
        }
        ranked.insert(
            (Reverse(prompts), Reverse(person_chats), name),
            Project {
                name: name.to_owned(),
                chats: keys.len() as u64,
                person_chats,
                prompts,
                share: shares::fraction(prompts, core.numbers.prompts)?,
                interruptions: interruptions.map(|_| interrupted),
                pushback: pushback.map(|_| pushed),
            },
        );
    }
    Ok(ranked.into_values().take(3).collect())
}
