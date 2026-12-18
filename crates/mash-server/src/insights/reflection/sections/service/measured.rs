//! Read independent paid scores; ordinary section reads never prune them.
use super::{
    Error, Generator, Inputs, Provenance, Result, Section, Via, Work, bounds, reflection, remaining,
};
use reflection::{facts, friction, memory, store};

pub(super) fn provenance(
    input: &Inputs<'_, '_>,
    model: Option<String>,
    generated_at: String,
    work: &Work<'_>,
) -> Result<Provenance> {
    let period = &input.history.period.original;
    work.allocation(
        size_of::<Provenance>()
            .saturating_add(period.start.len())
            .saturating_add(period.end.len())
            .saturating_add(period.time_zone.len())
            .saturating_add(input.history.dataset.source_revision.len())
            .saturating_add(model.as_ref().map_or(0, String::capacity))
            .saturating_add(generated_at.capacity()),
    )?;
    Ok(Provenance {
        period: period.clone(),
        source_revision: input.history.dataset.source_revision.clone(),
        generated_by: Generator {
            via: Via::Mashy,
            agent: None,
            model,
        },
        generated_at,
    })
}

pub(super) fn unchanged(input: &Inputs<'_, '_>, request: &Section, work: &Work<'_>) -> Result<()> {
    let fingerprint = memory_fingerprint(
        input,
        &remaining(work, input.history.retained_bytes(work)?)?,
    )?;
    let source = input.history.fingerprint(&remaining(
        work,
        bounds::memory(input, work)?
            .saturating_add(fingerprint.as_ref().map_or(0, String::capacity)),
    )?)?;
    if Some(source.as_str()) != request.expected_history_fingerprint.as_deref()
        || Some(input.history.dataset.source_revision.as_str())
            != request.expected_source_revision.as_deref()
        || fingerprint != request.expected_memory_fingerprint
    {
        return Err(Error::HistoryChanged);
    }
    Ok(())
}

pub(super) fn memory_fingerprint(
    input: &Inputs<'_, '_>,
    work: &Work<'_>,
) -> Result<Option<String>> {
    Ok(input
        .memory
        .map(|rows| memory::fingerprint(rows, work))
        .transpose()?)
}

pub(super) fn build(
    input: &Inputs<'_, '_>,
    work: &Work<'_>,
) -> Result<mash_protocol::insights::reflection::Context> {
    let scope = bounds::scope(
        &input.definition,
        &remaining(work, bounds::sources(input, work)?)?,
    )?;
    let store = store::Store::open(
        input.root,
        Some(scope),
        &remaining(work, bounds::sources(input, work)?)?,
    )?;
    let held = store.retained_bytes(work)?;
    let saved = store.scores(
        input.definition.scope.nodes.as_deref(),
        input.history.period,
        &remaining(work, held.saturating_add(bounds::sources(input, work)?))?,
    )?;
    let extra = saved.as_ref().map_or(Ok(0), |saved| -> Result<_> {
        Ok(saved
            .retained_bytes(work)?
            .saturating_sub(friction::input_bytes(&saved.pushback, work)?))
    })?;
    Ok(facts::build(
        input.history,
        &facts::Inputs {
            interruptions: input.interruptions,
            scores: saved.as_ref().map(|saved| &saved.pushback),
            memory: input.memory,
        },
        &remaining(work, held.saturating_add(extra))?,
    )?)
}
