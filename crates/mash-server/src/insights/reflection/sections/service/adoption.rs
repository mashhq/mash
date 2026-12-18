//! Hold the old lock until all paid sections are durable, then retire only prose.
use super::{Inputs, Result, Via, Work, bounds, documents, reflection, remaining, storage};
use reflection::{lifecycle, store};

pub(super) fn adopt(input: &Inputs<'_, '_>, work: &Work<'_>) -> Result<()> {
    let base = bounds::base(input, work)?;
    let sources = bounds::sources(input, work)?;
    let scope = bounds::scope(
        &input.definition,
        &remaining(work, base.saturating_add(sources))?,
    )?;
    let old = store::Store::open(
        input.root,
        Some(scope),
        &remaining(work, base.saturating_add(sources))?,
    )?;
    let held = base.saturating_add(old.retained_bytes(work)?);
    let child = remaining(work, held.saturating_add(sources))?;
    let lock = old.writeup_lock(&child)?;
    let Some(saved) = old.get_locked(
        input.definition.scope.nodes.as_deref(),
        input.history.period,
        &lock,
        &child,
    )?
    else {
        return Ok(());
    };
    let saved_bytes = saved.retained_bytes(work)?;
    if saved.writeup.generated_by.via == Via::Mashy
        && !lifecycle::removed(&saved, input.history, input.memory, &remaining(work, held)?)?
    {
        let key = documents::scope_key(
            &input.definition,
            input.history.period,
            &remaining(
                work,
                held.saturating_add(sources).saturating_add(saved_bytes),
            )?,
        )?;
        let sections = storage::Store::open(
            input.root,
            &remaining(
                work,
                held.saturating_add(sources)
                    .saturating_add(saved_bytes)
                    .saturating_add(key.capacity()),
            )?,
        )?;
        sections.adopt(
            &key,
            saved,
            &remaining(
                work,
                held.saturating_add(sources)
                    // The original envelope bounds each section's cloned
                    // metadata and paid text; storage charges the original.
                    .saturating_add(saved_bytes)
                    .saturating_add(sections.retained_bytes(work)?)
                    .saturating_add(key.capacity()),
            )?,
        )?;
    } else {
        drop(saved);
    }
    // Both branches release saved before retirement; scores are independent.
    old.retire_locked(
        input.definition.scope.nodes.as_deref(),
        input.history.period,
        &lock,
        &child,
    )?;
    Ok(())
}
