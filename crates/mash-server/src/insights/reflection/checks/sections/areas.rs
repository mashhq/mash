use super::{Check, Context, PeriodHistory, Result, Writeup};
use mash_protocol::insights::reflection::Area;
use std::collections::{BTreeMap, BTreeSet};

pub(super) fn validate(
    writeup: &Writeup,
    history: &PeriodHistory<'_>,
    facts: &Context,
    check: &mut Check<'_, '_>,
) -> Result<()> {
    if writeup.areas.len() > Area::ALL.len() {
        check.push("areas", "must hold at most 11 items.")?;
    }
    // Python Counter reports repeated names in their first insertion order.
    let mut occurrences = [0usize; 11];
    for area in &writeup.areas {
        check.work.check()?;
        let position = Area::ALL
            .iter()
            .position(|listed| *listed == area.area)
            .unwrap_or(0);
        occurrences[position] += 1;
    }
    let mut seen = [false; 11];
    for area in &writeup.areas {
        check.work.check()?;
        let position = Area::ALL
            .iter()
            .position(|listed| *listed == area.area)
            .unwrap_or(0);
        if seen[position] {
            continue;
        }
        seen[position] = true;
        if occurrences[position] > 1 {
            let name = match area.area {
                Area::UiUx => "ui_ux",
                Area::Performance => "performance",
                Area::Reliability => "reliability",
                Area::CodeQuality => "code_quality",
                Area::Testing => "testing",
                Area::Docs => "docs",
                Area::ToolingDeploy => "tooling_deploy",
                Area::SecurityPrivacy => "security_privacy",
                Area::ProductStrategy => "product_strategy",
                Area::DataResearch => "data_research",
                Area::Communication => "communication",
            };
            check.push("areas", &format!("names {name} twice."))?;
        }
    }
    let mut held = BTreeMap::<_, usize>::new();
    for (index, area) in writeup.areas.iter().enumerate() {
        check.work.check()?;
        let field = format!("areas[{index}].chats");
        check.count(&field, area.chats.len(), 1, 300)?;
        let mut keys = BTreeSet::new();
        let mut duplicate = false;
        for chat in &area.chats {
            check.work.check()?;
            duplicate |= !keys.insert((chat.source_id.as_str(), chat.chat_id.as_str()));
        }
        if duplicate {
            check.push(&field, "lists a chat twice.")?;
        }
        for (position, chat) in area.chats.iter().enumerate() {
            check.work.check()?;
            if !history
                .chats
                .contains_key(&(chat.source_id.as_str(), chat.chat_id.as_str()))
            {
                check.push(
                    &format!("{field}[{position}]"),
                    "is not a chat of this period.",
                )?;
            }
        }
        for key in keys {
            *held.entry(key).or_default() += 1;
        }
    }
    let mut crowded = 0;
    for times in held.values() {
        check.work.check()?;
        crowded += usize::from(*times > 2);
    }
    if crowded != 0 {
        check.push(
            "areas",
            &format!("put {crowded} chats in more than 2 areas; give each chat at most 2."),
        )?;
    }
    let mut untagged = 0;
    for chat in &facts.chats {
        check.work.check()?;
        untagged += usize::from(!held.contains_key(&(
            chat.reference.source_id.as_str(),
            chat.reference.chat_id.as_str(),
        )));
    }
    if untagged > (facts.chats.len() / 5).max(1) {
        check.push("areas", &format!("leave {untagged} of the period's {} chats untagged; tag nearly every chat with an area.", facts.chats.len()))?;
    }
    Ok(())
}
