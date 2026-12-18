//! Topic membership, duplicate detection and context coverage.
use super::super::history::PeriodHistory;
use super::{Check, Result};
use mash_protocol::insights::reflection::{Context, Writeup};
use std::collections::BTreeSet;

pub(super) fn validate(
    writeup: &Writeup,
    history: &PeriodHistory<'_>,
    facts: &Context,
    check: &mut Check<'_, '_>,
) -> Result<()> {
    check.count("topics", writeup.topics.len(), 3, 8)?;
    let mut held = BTreeSet::new();
    for (index, topic) in writeup.topics.iter().enumerate() {
        check.work.check()?;
        let field = format!("topics[{index}]");
        check.text(&format!("{field}.name"), &topic.name, 40)?;
        check.text(&format!("{field}.description"), &topic.description, 120)?;
        check.count(&format!("{field}.chats"), topic.chats.len(), 1, 200)?;
        let mut keys = BTreeSet::new();
        let mut duplicate = false;
        for chat in &topic.chats {
            check.work.check()?;
            let key = (chat.source_id.as_str(), chat.chat_id.as_str());
            duplicate |= !keys.insert(key);
            held.insert(key);
        }
        if duplicate {
            check.push(&format!("{field}.chats"), "lists a chat twice.")?;
        }
        for (position, chat) in topic.chats.iter().enumerate() {
            check.work.check()?;
            if !history
                .chats
                .contains_key(&(chat.source_id.as_str(), chat.chat_id.as_str()))
            {
                check.push(
                    &format!("{field}.chats[{position}]"),
                    "is not a chat of this period.",
                )?;
            }
        }
    }
    let mut missing = 0;
    for chat in &facts.chats {
        check.work.check()?;
        if !held.contains(&(
            chat.reference.source_id.as_str(),
            chat.reference.chat_id.as_str(),
        )) {
            missing += 1;
        }
    }
    if missing > (facts.chats.len() / 10).max(1) {
        check.push(
            "topics",
            &format!(
                "leave out {missing} of the period's {} chats; put nearly every chat in a topic.",
                facts.chats.len()
            ),
        )?;
    }
    Ok(())
}
