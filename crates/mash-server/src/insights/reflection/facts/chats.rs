//! Chat rows preserve their actual opening even when it was copied into a fork.
use super::{ChatKey, Core, PeriodHistory, Result, Work};
use crate::insights::{analysis::topics::Error, reflection::Error as ReflectionError};
use mash_model::chat_start::StartMode;
use mash_protocol::insights::reflection::{ChatRef, ContextChat, Started};
use std::collections::BTreeMap;

pub(super) fn build(
    history: &PeriodHistory<'_>,
    core: &Core<'_>,
    interruptions: Option<&BTreeMap<ChatKey<'_>, u64>>,
    pushback: Option<&BTreeMap<ChatKey<'_>, usize>>,
    work: &Work<'_>,
) -> Result<Vec<ContextChat>> {
    let mut first = BTreeMap::<_, &super::super::history::Prompt<'_>>::new();
    for prompt in &history.prompts {
        work.check()?;
        let row = prompt.message.row;
        let key = (row.source_id.as_str(), row.chat_id.as_str());
        first
            .entry(key)
            .and_modify(|previous| {
                if row.created_at.unwrap_or(0) < previous.message.row.created_at.unwrap_or(0) {
                    *previous = prompt;
                }
            })
            .or_insert(prompt);
    }
    let mut output = Vec::new();
    output
        .try_reserve_exact(core.listed.len())
        .map_err(|_| Error::Budget)?;
    for &key in &core.listed {
        work.check()?;
        let chat = history.chats[&key];
        let prompt = first.get(&key).ok_or(ReflectionError::InvalidDataset(
            "prompted chat has no opening",
        ))?;
        let started_at = chat
            .started_at
            .unwrap_or(prompt.message.row.created_at.unwrap_or(0));
        output.push(ContextChat {
            reference: ChatRef {
                source_id: key.0.to_owned(),
                chat_id: key.1.to_owned(),
            },
            title: chat
                .title
                .as_deref()
                .filter(|title| !title.is_empty())
                .unwrap_or(key.1)
                .chars()
                .take(160)
                .collect(),
            first_prompt: prompt.text.chars().take(280).collect(),
            repository: core.repositories[&key].clone(),
            agent: chat.agent.as_str().to_owned(),
            machine: history
                .nodes
                .get(key.0)
                .copied()
                .unwrap_or(key.0)
                .to_owned(),
            prompts: core.own[&key] as u64,
            started_at: Some(history.period.seconds_iso(started_at)?),
            started: match chat.started {
                StartMode::Unknown => None,
                StartMode::Interactive => Some(Started::Interactive),
                StartMode::Headless => Some(Started::Headless),
            },
            cluster: None,
            interruptions: interruptions.map(|counts| counts.get(&key).copied().unwrap_or(0)),
            pushback: if chat.started == StartMode::Headless {
                None
            } else {
                pushback.map(|counts| counts.get(&key).copied().unwrap_or(0) as u64)
            },
        });
    }
    Ok(output)
}
