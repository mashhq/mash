//! Coexisting history, writeup, facts, temporary memberships and error output.
use super::{
    super::{
        Work,
        context_size::{self, Size},
        history::PeriodHistory,
    },
    Result,
};
use mash_protocol::insights::reflection::{Action, Context, Observation, Quote, Writeup};

fn evidence(values: &Vec<Quote>, size: &mut Size<'_, '_>) -> super::super::Result<()> {
    size.vector(values)?;
    for quote in values {
        size.string(&quote.source_id)?;
        size.string(&quote.chat_id)?;
        size.string(&quote.message_id)?;
        size.string(&quote.quote)?;
    }
    Ok(())
}
fn observation(row: &Observation, size: &mut Size<'_, '_>) -> super::super::Result<()> {
    size.string(&row.title)?;
    size.string(&row.detail)?;
    evidence(&row.evidence, size)
}
pub(in super::super) fn writeup_bytes(
    value: &Writeup,
    work: &Work<'_>,
) -> super::super::Result<usize> {
    let mut size = Size::new(size_of::<Writeup>(), work)?;
    for text in [
        &value.period.start,
        &value.period.end,
        &value.period.time_zone,
        &value.source_revision,
        &value.generated_at,
        &value.headline,
        &value.summary,
    ] {
        size.string(text)?;
    }
    size.optional(value.generated_by.agent.as_ref())?;
    size.optional(value.generated_by.model.as_ref())?;
    size.optional(value.time_pattern.as_ref())?;
    size.vector(&value.topics)?;
    for topic in &value.topics {
        size.string(&topic.name)?;
        size.string(&topic.description)?;
        size.vector(&topic.chats)?;
        for chat in &topic.chats {
            size.string(&chat.source_id)?;
            size.string(&chat.chat_id)?;
        }
    }
    size.vector(&value.areas)?;
    for area in &value.areas {
        size.vector(&area.chats)?;
        size.vector(&area.projects)?;
        for chat in &area.chats {
            size.string(&chat.source_id)?;
            size.string(&chat.chat_id)?;
        }
        for project in &area.projects {
            size.string(&project.name)?;
        }
    }
    size.vector(&value.observations)?;
    for row in &value.observations {
        observation(row, &mut size)?;
    }
    size.vector(&value.projects)?;
    for project in &value.projects {
        size.string(&project.repository)?;
        size.vector(&project.tendencies)?;
        for row in &project.tendencies {
            observation(row, &mut size)?;
        }
    }
    size.vector(&value.frictions)?;
    for row in &value.frictions {
        size.string(&row.title)?;
        size.string(&row.detail)?;
        evidence(&row.evidence, &mut size)?;
        size.string(&row.fix.title)?;
        size.string(&row.fix.detail)?;
        size.vector(&row.fix.actions)?;
        for action in &row.fix.actions {
            match action {
                Action::Memory { statement } => size.string(statement)?,
                Action::Skill { name, body } => {
                    size.string(name)?;
                    size.string(body)?;
                }
                Action::AgentsMd { path, diff } => {
                    size.string(path)?;
                    size.string(diff)?;
                }
            }
        }
    }
    size.vector(&value.automations)?;
    for row in &value.automations {
        size.string(&row.instruction)?;
        evidence(&row.evidence, &mut size)?;
        size.string(&row.automation.title)?;
        size.string(&row.automation.detail)?;
        size.string(&row.automation.draft)?;
    }
    size.vector(&value.questions)?;
    for row in &value.questions {
        size.string(&row.text)?;
        size.string(&row.prompt)?;
    }
    Ok(size.bytes)
}

pub(super) fn cited(
    value: &Writeup,
    history: &PeriodHistory<'_>,
    work: &Work<'_>,
) -> Result<usize> {
    let bytes = history
        .retained_bytes(work)?
        .saturating_add(writeup_bytes(value, work)?)
        .saturating_add(4096);
    work.allocation(bytes)?;
    Ok(bytes)
}

pub(super) fn admit(
    value: &Writeup,
    history: &PeriodHistory<'_>,
    facts: &Context,
    work: &Work<'_>,
) -> Result<usize> {
    let input =
        cited(value, history, work)?.saturating_add(context_size::retained_bytes(facts, work)?);
    // At most a few tree nodes per input reference; output project shares
    // coexist with the old area project vectors until each row is replaced.
    let mut references = facts.chats.len().saturating_add(history.chats.len());
    for topic in &value.topics {
        work.check()?;
        references = references.saturating_add(topic.chats.len());
    }
    for area in &value.areas {
        work.check()?;
        references = references.saturating_add(area.chats.len());
    }
    let mut names = 0usize;
    for project in &value.projects {
        work.check()?;
        names = names.saturating_add(project.repository.capacity().saturating_add(128));
    }
    let mut listed = 0usize;
    for project in &facts.projects {
        work.check()?;
        listed = listed.saturating_add(project.name.capacity().saturating_add(128));
    }
    let retained = input
        .saturating_add(references.saturating_mul(512))
        .saturating_add(names.saturating_mul(value.areas.len().saturating_add(4)))
        .saturating_add(listed.saturating_mul(8))
        .saturating_add(512 * 1024);
    work.allocation(retained)?;
    Ok(retained)
}
