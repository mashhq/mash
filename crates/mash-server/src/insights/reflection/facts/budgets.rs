//! Every fact phase reserves its live inputs and the already-built context.
use super::{Core, Inputs, PeriodHistory, Result, Work};
use crate::insights::{
    analysis::topics::Error,
    reflection::{
        context_size::{self, Size},
        friction, memory,
    },
};
use mash_protocol::{analytics::Source, insights::reflection::Context};

pub(super) fn inputs(input: &Inputs<'_>, work: &Work<'_>) -> Result<usize> {
    let mut size = Size::new(size_of::<Inputs<'_>>(), work)?;
    if let Some(rows) = input.interruptions {
        size.add(size_of_val(rows))?;
        size.vector(rows)?;
        for row in rows {
            if row.count == 0 {
                return Err(super::Error::InvalidDataset(
                    "interruption counts must be positive",
                ));
            }
            size.string(&row.source_id)?;
            size.string(&row.chat_id)?;
        }
    }
    if let Some(scores) = input.scores {
        friction::validate(scores, work)?;
        size.add(friction::input_bytes(scores, work)?)?;
    }
    if let Some(rows) = input.memory {
        size.add(memory::input_bytes(rows, work)?)?;
    }
    Ok(size.bytes)
}

pub(super) fn minus<'a>(work: &Work<'a>, bytes: usize) -> Result<Work<'a>> {
    work.check()?;
    Ok(Work {
        deadline: work.deadline,
        cancelled: work.cancelled,
        max_bytes: work.max_bytes.checked_sub(bytes).ok_or(Error::Budget)?,
    })
}

pub(super) fn ancestry(
    history: &PeriodHistory<'_>,
    core: &Core<'_>,
    work: &Work<'_>,
) -> Result<usize> {
    history
        .retained_bytes(work)?
        .checked_add(core.retained_bytes)
        .and_then(|n| n.checked_add(size_of::<Core<'_>>()))
        .ok_or_else(|| Error::Budget.into())
}

pub(super) fn external(context: &Context, bytes: usize, work: &Work<'_>) -> Result<usize> {
    bytes
        .checked_add(context_size::retained_bytes(context, work)?)
        .ok_or_else(|| Error::Budget.into())
}

/// Before cloning metadata or assembling distributions, allow simultaneous
/// cloned names, ordered map nodes, chat rows and bounded presentation strings.
pub(super) fn workspace(history: &PeriodHistory<'_>, work: &Work<'_>) -> Result<()> {
    let mut size = Size::new(64 * 1024, work)?;
    size.add(history.chats.len().checked_mul(4096).ok_or(Error::Budget)?)?;
    size.add(
        history
            .prompts
            .len()
            .checked_mul(128)
            .ok_or(Error::Budget)?,
    )?;
    size.add(
        history
            .dataset
            .sources
            .len()
            .checked_mul(size_of::<Source>())
            .ok_or(Error::Budget)?,
    )?;
    size.string(&history.dataset.source_revision)?;
    for source in &history.dataset.sources {
        size.string(&source.id)?;
        size.string(&source.node)?;
        size.string(&source.record_revision)?;
    }
    size.strings(&history.dataset.warnings)?;
    for name in [
        &history.period.original.start,
        &history.period.original.end,
        &history.period.original.time_zone,
    ] {
        size.string(name)?;
    }
    for chat in history.chats.values() {
        // A shared source label is copied into every listed chat and into both
        // machine distributions. Admit those copies before constructing them.
        let machine = history
            .nodes
            .get(chat.source_id.as_str())
            .copied()
            .unwrap_or(chat.source_id.as_str());
        size.add(machine.len().checked_mul(8).ok_or(Error::Budget)?)?;
        for value in [
            Some(&chat.source_id),
            Some(&chat.id),
            chat.title.as_ref(),
            chat.project_key.as_ref(),
            chat.project_name.as_ref(),
            chat.repository.as_ref(),
            chat.project.as_ref(),
        ]
        .into_iter()
        .flatten()
        {
            size.add(value.capacity().checked_mul(8).ok_or(Error::Budget)?)?;
        }
    }
    Ok(())
}
