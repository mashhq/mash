//! Areas and automations as Mashy writes them. Areas are tagged like topics
//! are placed: by the numbers of the context's chats, `[n, "area"]` or
//! `[n, "area", "area"]`. Like topics, areas must hold nearly every chat: a
//! chat that truly attended to none may be left out, up to [`allowance`],
//! because shares of a month that only a few chats were tagged in say little.
//! Mash turns them into each area's chats and refuses unknown area names and
//! numbers and the chats left out, naming them.
//! An automation names the repeat it rests on by its number `n`, and Mash
//! fills in how often that repeat was typed; the Insights runtime counts again
//! when it saves.
use mash_protocol::insights::reflection::{
    Area, AreaTag, Automation, AutomationDraft, ChatRef, Context, Quote, RepeatKind, RepeatSource,
};
use serde::Deserialize;
use serde_json::Value;
use std::fmt::Write as _;

/// One chat's areas: its number from 1, then one or two area names.
pub(super) type Tagging = Vec<Value>;

/// An automation as the model writes it; Mash adds the counts.
/// Counts a model copies from the context are ignored: Mash's replace them.
#[derive(Deserialize, schemars::JsonSchema)]
pub(super) struct Proposed {
    based_on: RepeatSource,
    #[schemars(length(max = 160))]
    instruction: String,
    #[serde(default)]
    icon: Option<mash_model::topic_icon::TopicIcon>,
    #[schemars(length(min = 1, max = 5))]
    evidence: Vec<Quote>,
    automation: AutomationDraft,
}

/// Listed chats the areas may leave out: a fifth, and at least one. The
/// Insights runtime applies the same rule when it saves
/// (`untagged_allowance` in `insights/src/mash/insights/reflection/sections.py`).
pub(super) fn allowance(listed: usize) -> usize {
    (listed / 5).max(1)
}

/// Each area with its chats, in the order of [`Area::ALL`], or every problem
/// with the taggings, one field a line.
pub(super) fn areas(taggings: &[Tagging], context: &Context) -> Result<Vec<AreaTag>, Vec<String>> {
    let mut problems = Vec::new();
    let mut chosen: Vec<Vec<Area>> = vec![Vec::new(); context.chats.len()];
    for (index, tagging) in taggings.iter().enumerate() {
        let field = format!("areas[{index}]");
        let Some((first, names)) = tagging.split_first() else {
            problems.push(format!("{field}: must be [n, area] or [n, area, area]."));
            continue;
        };
        if names.is_empty() || names.len() > 2 {
            problems.push(format!("{field}: must be [n, area] or [n, area, area]."));
            continue;
        }
        let slot = first
            .as_u64()
            .and_then(|number| usize::try_from(number).ok())
            .and_then(|number| number.checked_sub(1))
            .and_then(|position| chosen.get_mut(position));
        let Some(slot) = slot else {
            problems.push(format!("{field}: {first} is not the n of a chats[] item."));
            continue;
        };
        for name in names {
            match serde_json::from_value::<Area>(name.clone()) {
                Ok(area) if !slot.contains(&area) => slot.push(area),
                Ok(_) => {}
                Err(_) => problems.push(format!("{field}: {name} is not one of the areas.")),
            }
        }
        if slot.len() > 2 {
            problems.push(format!("{field}: a chat has at most two areas."));
        }
    }
    let untagged: Vec<usize> = chosen
        .iter()
        .enumerate()
        .filter(|(_, areas)| areas.is_empty())
        .map(|(position, _)| position + 1)
        .collect();
    if untagged.len() > allowance(chosen.len()) {
        let mut line = format!(
            "areas: {} of the {} chats have no area; tag each with the area its work attended to:",
            untagged.len(),
            chosen.len()
        );
        for (index, chat) in untagged.iter().enumerate() {
            let separator = if index == 0 { " " } else { ", " };
            let _ = write!(line, "{separator}{chat}");
        }
        line.push('.');
        problems.push(line);
    }
    if !problems.is_empty() {
        return Err(problems);
    }
    Ok(Area::ALL
        .iter()
        .filter_map(|area| {
            let chats: Vec<ChatRef> = context
                .chats
                .iter()
                .zip(&chosen)
                .filter(|(_, areas)| areas.contains(area))
                .map(|(chat, _)| chat.reference.clone())
                .collect();
            (!chats.is_empty()).then(|| AreaTag {
                area: *area,
                chats,
                share: None,
                projects: Vec::new(),
            })
        })
        .collect())
}

/// The automations with the counts of the repeats they rest on, or every
/// problem with what they rest on.
pub(super) fn automations(
    proposed: Vec<Proposed>,
    context: &Context,
) -> Result<Vec<Automation>, Vec<String>> {
    let mut problems = Vec::new();
    let mut counted = Vec::new();
    for (index, item) in proposed.into_iter().enumerate() {
        let n = usize::try_from(item.based_on.n)
            .ok()
            .and_then(|n| n.checked_sub(1));
        let (list, counts) = match item.based_on.kind {
            RepeatKind::Instruction => (
                "repeated_instructions",
                n.and_then(|n| context.repeated_instructions.get(n))
                    .map(|repeat| (repeat.times, repeat.chats)),
            ),
            RepeatKind::Similar => (
                "similar_instructions",
                n.and_then(|n| context.similar_instructions.get(n))
                    .map(|repeat| (repeat.times, repeat.chats)),
            ),
        };
        let Some((times, chats)) = counts else {
            problems.push(format!(
                "automations[{index}].based_on: is not the n of a {list} item."
            ));
            continue;
        };
        counted.push(Automation {
            based_on: item.based_on,
            instruction: item.instruction,
            icon: item.icon,
            times,
            chats,
            evidence: item.evidence,
            automation: item.automation,
        });
    }
    if problems.is_empty() {
        Ok(counted)
    } else {
        Err(problems)
    }
}
