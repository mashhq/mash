//! Actual request and returned capacities; section prose uses its existing walk.
use super::{
    Draft, Error, Generator, Inputs, Page, Provenance, Result, Section, SectionRead, SectionResult,
    Via, Work, documents, reflection, storage,
};
use mash_protocol::insights::reflection::Period;
use reflection::{
    checks,
    context_size::{self, Size},
    memory, store,
};

pub(super) fn interruptions(input: &Inputs<'_, '_>, work: &Work<'_>) -> Result<usize> {
    let mut size = Size::new(0, work)?;
    if let Some(rows) = input.interruptions {
        size.add(size_of_val(rows))?;
        size.vector(rows)?;
        for row in rows {
            work.check()?;
            size.string(&row.source_id)?;
            size.string(&row.chat_id)?;
        }
    }
    Ok(size.bytes)
}
pub(super) fn memory(input: &Inputs<'_, '_>, work: &Work<'_>) -> Result<usize> {
    Ok(input
        .memory
        .map_or(Ok(0), |rows| memory::input_bytes(rows, work))?)
}
pub(super) fn sources(input: &Inputs<'_, '_>, work: &Work<'_>) -> Result<usize> {
    Ok(input
        .history
        .retained_bytes(work)?
        .saturating_add(memory(input, work)?))
}
pub(super) fn base(input: &Inputs<'_, '_>, work: &Work<'_>) -> Result<usize> {
    Ok(documents::definition_bytes(&input.definition, work)?
        .saturating_add(input.root.as_os_str().len().saturating_mul(4))
        .saturating_add(interruptions(input, work)?)
        .saturating_add(size_of_val(input))
        .saturating_add(64 * 1024))
}

fn draft_bytes(draft: &mut Draft, work: &Work<'_>) -> Result<usize> {
    let kind = draft.kind();
    let moved = std::mem::replace(
        draft,
        Draft::TimePattern {
            time_pattern: None,
            time_pattern_icon: None,
        },
    );
    let envelope = super::super::as_writeup(
        moved,
        Provenance {
            period: Period {
                start: String::new(),
                end: String::new(),
                time_zone: String::new(),
            },
            source_revision: String::new(),
            generated_at: String::new(),
            generated_by: Generator {
                via: Via::Mashy,
                agent: None,
                model: None,
            },
        },
    );
    let bytes = checks::writeup_bytes(&envelope, work);
    *draft = super::super::split(envelope)
        .into_iter()
        .find(|value| value.kind() == kind)
        .ok_or(Error::InvalidRequest)?;
    Ok(bytes?
        .saturating_sub(size_of::<mash_protocol::insights::reflection::Writeup>())
        .saturating_add(size_of::<Draft>()))
}

pub(in crate::insights::reflection) fn request_bytes(
    value: &mut Section,
    work: &Work<'_>,
) -> Result<usize> {
    let mut size = Size::new(size_of::<Section>(), work)?;
    for text in [
        &value.model,
        &value.expected_history_fingerprint,
        &value.expected_memory_fingerprint,
        &value.expected_source_revision,
    ] {
        size.optional(text.as_ref())?;
    }
    if let Some(draft) = &mut value.draft {
        size.add(draft_bytes(draft, work)?.saturating_sub(size_of::<Draft>()))?;
    }
    Ok(size.bytes)
}
pub(in crate::insights::reflection) fn validate(value: &Section) -> Result<()> {
    let written = value.draft.is_some();
    if written != value.model.is_some()
        || written != value.expected_history_fingerprint.is_some()
        || written != value.expected_source_revision.is_some()
        || value
            .draft
            .as_ref()
            .is_some_and(|draft| draft.kind() != value.kind)
        || value
            .model
            .as_ref()
            .is_some_and(|model| !(1..=200).contains(&model.chars().take(201).count()))
    {
        return Err(Error::InvalidRequest);
    }
    Ok(())
}
pub(in crate::insights::reflection) fn result_bytes(
    value: &mut Option<SectionResult>,
    work: &Work<'_>,
) -> Result<usize> {
    let bytes = size_of_val(value).saturating_add(value.as_mut().map_or(Ok(0), |value| {
        storage::retained_bytes(&mut value.saved, work)
    })?);
    work.allocation(bytes)?;
    Ok(bytes)
}
pub(super) fn item(value: &mut SectionRead, work: &Work<'_>) -> Result<usize> {
    Ok(size_of::<SectionRead>()
        .saturating_add(value.id.capacity())
        .saturating_add(
            result_bytes(&mut value.result, work)?.saturating_sub(size_of_val(&value.result)),
        ))
}
pub(in crate::insights::reflection) fn page_bytes(
    value: &mut Page,
    work: &Work<'_>,
) -> Result<usize> {
    let mut size = Size::new(size_of::<Page>(), work)?;
    size.add(
        context_size::retained_bytes(&value.context, work)?
            .saturating_sub(size_of_val(&value.context)),
    )?;
    size.optional(value.memory_fingerprint.as_ref())?;
    size.vector(&value.sections)?;
    for row in &mut value.sections {
        size.add(item(row, work)?.saturating_sub(size_of::<SectionRead>()))?;
    }
    Ok(size.bytes)
}

/// Same actual scope vocabulary as legacy paid monthly storage, no model query.
pub(in crate::insights::reflection) fn scope(
    definition: &mash_protocol::insights::documents::Definition,
    work: &Work<'_>,
) -> Result<store::Scope> {
    let value = &definition.scope;
    let mut agents = 0usize;
    if let Some(values) = &value.agents {
        for value in values {
            work.check()?;
            agents = agents
                .saturating_add(size_of::<String>())
                .saturating_add(value.as_str().len());
        }
    }
    work.allocation(
        documents::definition_bytes(definition, work)?
            .saturating_mul(2)
            .saturating_add(agents),
    )?;
    let mut scope = store::Scope {
        agents: value.agents.as_ref().map(|agents| {
            agents
                .iter()
                .map(|agent| agent.as_str().to_owned())
                .collect()
        }),
        exclude_subagents: value.exclude_subagents,
        exporters: value.exporters.clone(),
        nodes: value.nodes.clone(),
        projects: value.projects.clone(),
        sources: value.sources.clone(),
        subjects: value.subjects.clone(),
        topics: value.topics.clone(),
    };
    scope.canonical(work)?;
    Ok(scope)
}

/// Admit the new owned reference vectors and the borrowed-name set before
/// storage constructs them. Duplicated memory names only reduce this bound.
pub(super) fn references(input: &Inputs<'_, '_>, work: &Work<'_>) -> Result<usize> {
    let mut size = Size::new(1024, work)?;
    for (source, id) in input.history.chats.keys() {
        work.check()?;
        size.add(size_of::<mash_protocol::insights::reflection::ChatRef>())?;
        size.add(source.len().saturating_add(id.len()))?;
    }
    if let Some(rows) = input.memory {
        for row in &rows.records {
            work.check()?;
            size.add(size_of::<mash_protocol::insights::document_sections::RecordRef>() + 384)?;
            size.add(row.source_id.len().saturating_add(row.id.len()))?;
        }
    }
    Ok(size.bytes)
}
