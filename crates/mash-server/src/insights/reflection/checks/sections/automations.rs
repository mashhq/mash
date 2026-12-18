use super::{Check, Context, PeriodHistory, Result, Writeup};
use mash_protocol::insights::reflection::{MessageRef, RepeatKind, RepeatSource};

pub(in super::super) fn repeat<'a>(
    facts: &'a Context,
    source: &RepeatSource,
) -> Option<(u64, u64, &'a [MessageRef])> {
    let index = usize::try_from(source.n).ok()?.checked_sub(1)?;
    match source.kind {
        RepeatKind::Instruction => facts
            .repeated_instructions
            .get(index)
            .map(|r| (r.times, r.chats, r.messages.as_slice())),
        RepeatKind::Similar => facts
            .similar_instructions
            .get(index)
            .map(|r| (r.times, r.chats, r.messages.as_slice())),
    }
}

pub(super) fn validate(
    writeup: &Writeup,
    history: &PeriodHistory<'_>,
    facts: &Context,
    check: &mut Check<'_, '_>,
) -> Result<()> {
    check.count("automations", writeup.automations.len(), 0, 4)?;
    for (index, item) in writeup.automations.iter().enumerate() {
        let field = format!("automations[{index}]");
        check.text(&format!("{field}.instruction"), &item.instruction, 160)?;
        check.text(
            &format!("{field}.automation.title"),
            &item.automation.title,
            90,
        )?;
        check.text(
            &format!("{field}.automation.detail"),
            &item.automation.detail,
            240,
        )?;
        check.text(
            &format!("{field}.automation.draft"),
            &item.automation.draft,
            2000,
        )?;
    }
    for (index, item) in writeup.automations.iter().enumerate() {
        check.work.check()?;
        let field = format!("automations[{index}]");
        let mut occurrences = 0;
        for other in &writeup.automations {
            check.work.check()?;
            occurrences += usize::from(
                other.based_on.kind == item.based_on.kind && other.based_on.n == item.based_on.n,
            );
        }
        if occurrences > 1 {
            check.push(
                &format!("{field}.based_on"),
                "another automation rests on it too.",
            )?;
        }
        let repeated = repeat(facts, &item.based_on);
        if repeated.is_none() {
            let name = if item.based_on.kind == RepeatKind::Instruction {
                "repeated_instructions"
            } else {
                "similar_instructions"
            };
            check.push(
                &format!("{field}.based_on"),
                &format!("is not the n of a {name} item."),
            )?;
        }
        check.evidence(&format!("{field}.evidence"), &item.evidence, history)?;
        if let Some((_, _, messages)) = repeated {
            for (place, quote) in item.evidence.iter().enumerate() {
                check.work.check()?;
                let key = (
                    quote.source_id.as_str(),
                    quote.chat_id.as_str(),
                    quote.message_id.as_str(),
                );
                let mut allowed = false;
                for message in messages {
                    check.work.check()?;
                    allowed |= message.source_id == quote.source_id
                        && message.chat_id == quote.chat_id
                        && message.message_id == quote.message_id;
                }
                if history.messages.contains_key(&key) && !allowed {
                    check.push(
                        &format!("{field}.evidence[{place}]"),
                        "is not one of that repeat's messages.",
                    )?;
                }
            }
        }
    }
    Ok(())
}
