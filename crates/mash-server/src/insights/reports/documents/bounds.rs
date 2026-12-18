//! Concrete document capacities, including pinned chart definitions and spare space.
use super::{Definition, Result, SavedDocument, Work};
use mash_protocol::insights::documents::{DateRange, ReportSection};

pub(super) fn definition(value: &Definition, work: &Work<'_>) -> Result<usize> {
    let mut bytes = size_of::<Definition>()
        .saturating_add(value.name.capacity())
        .saturating_add(value.time_zone.capacity());
    let scope = &value.scope;
    for values in [
        &scope.nodes,
        &scope.projects,
        &scope.exporters,
        &scope.sources,
        &scope.topics,
        &scope.subjects,
    ]
    .into_iter()
    .flatten()
    {
        bytes = bytes.saturating_add(values.capacity().saturating_mul(size_of::<String>()));
        for value in values {
            work.check()?;
            bytes = bytes.saturating_add(value.capacity());
        }
    }
    if let Some(agents) = &scope.agents {
        bytes = bytes.saturating_add(
            agents
                .capacity()
                .saturating_mul(size_of::<mash_model::provider::Provider>()),
        );
    }
    match &value.period {
        DateRange::Month { month, .. } => {
            if let Some(month) = month {
                bytes = bytes.saturating_add(month.capacity());
            }
        }
        DateRange::Fixed { start, through } => {
            bytes = bytes
                .saturating_add(start.capacity())
                .saturating_add(through.capacity());
        }
        DateRange::Rolling { .. } => {}
    }
    bytes = bytes.saturating_add(
        value
            .sections
            .capacity()
            .saturating_mul(size_of::<ReportSection>()),
    );
    for section in &value.sections {
        work.check()?;
        match section {
            ReportSection::Builtin { id, .. } => {
                bytes = bytes.saturating_add(id.capacity());
            }
            ReportSection::Question { id, question, .. } => {
                bytes = bytes
                    .saturating_add(id.capacity())
                    .saturating_add(question.capacity());
            }
            ReportSection::Chart {
                id,
                chart_id,
                definition,
                ..
            } => {
                bytes = bytes
                    .saturating_add(id.capacity())
                    .saturating_add(chart_id.capacity())
                    .saturating_add(super::super::bounds::definition(definition, work)?);
            }
        }
        work.allocation(bytes)?;
    }
    work.allocation(bytes)?;
    Ok(bytes)
}
pub(super) fn saved(value: &SavedDocument, work: &Work<'_>) -> Result<usize> {
    let bytes = definition(&value.definition, work)?
        .saturating_sub(size_of::<Definition>())
        .saturating_add(size_of::<SavedDocument>())
        .saturating_add(value.id.capacity())
        .saturating_add(value.created_at.capacity())
        .saturating_add(value.updated_at.capacity());
    work.allocation(bytes)?;
    Ok(bytes)
}
