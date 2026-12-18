//! Compose written sections from already authorized, canonical service rows.
mod adoption;
mod bounds;
mod measured;
#[cfg(test)]
mod tests;

use super::storage;
use crate::insights::{
    reflection::{self, Work, history::PeriodHistory},
    reports::documents,
};
use mash_protocol::insights::{
    document_sections::{
        Draft, Page, Provenance, ReportSectionKind, SectionRead, SectionResult, State,
    },
    documents::{Definition, ReportSection},
    reflection::{Generator, InterruptedChat, Via, memory::MemoryRows},
};
use std::path::Path;

/// Definition has passed the released native document codec/canonicalization.
/// The caller owns authentication, scope selection and the enclosing raw buffer.
pub(in crate::insights::reflection) struct Inputs<'a, 'data> {
    pub definition: Definition,
    pub history: &'a PeriodHistory<'data>,
    pub memory: Option<&'a MemoryRows>,
    pub interruptions: Option<&'a Vec<InterruptedChat>>,
    pub root: &'a Path,
}

pub(in crate::insights::reflection) struct Section {
    pub kind: ReportSectionKind,
    pub draft: Option<Draft>,
    pub model: Option<String>,
    pub expected_history_fingerprint: Option<String>,
    pub expected_memory_fingerprint: Option<String>,
    pub expected_source_revision: Option<String>,
}

#[derive(Debug)]
pub(in crate::insights::reflection) enum Error {
    History(reflection::Error),
    Document(documents::Error),
    Store(reflection::store::Error),
    Section(storage::StorageError),
    Lifecycle(reflection::lifecycle::Error),
    InvalidRequest,
    HistoryChanged,
}
pub(in crate::insights::reflection) type Result<T> = std::result::Result<T, Error>;
impl std::fmt::Display for Error {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::History(error) => error.fmt(formatter),
            Self::Document(error) => write!(formatter, "document definition: {error:?}"),
            Self::Store(error) => error.fmt(formatter),
            Self::Section(error) => error.fmt(formatter),
            Self::Lifecycle(error) => error.fmt(formatter),
            Self::InvalidRequest => formatter.write_str("The written section request is invalid."),
            Self::HistoryChanged => formatter.write_str("The report's evidence changed while this section was written. Reload it before generating again."),
        }
    }
}
impl From<reflection::Error> for Error {
    fn from(value: reflection::Error) -> Self {
        Self::History(value)
    }
}
impl From<reflection::topics::Error> for Error {
    fn from(value: reflection::topics::Error) -> Self {
        Self::History(value.into())
    }
}
impl From<documents::Error> for Error {
    fn from(value: documents::Error) -> Self {
        Self::Document(value)
    }
}
impl From<reflection::store::Error> for Error {
    fn from(value: reflection::store::Error) -> Self {
        Self::Store(value)
    }
}
impl From<storage::StorageError> for Error {
    fn from(value: storage::StorageError) -> Self {
        Self::Section(value)
    }
}
impl From<reflection::lifecycle::Error> for Error {
    fn from(value: reflection::lifecycle::Error) -> Self {
        Self::Lifecycle(value)
    }
}

fn remaining<'a>(work: &Work<'a>, held: usize) -> Result<Work<'a>> {
    work.allocation(held)?;
    Ok(Work {
        max_bytes: work
            .max_bytes
            .checked_sub(held)
            .ok_or(reflection::topics::Error::Budget)?,
        ..*work
    })
}

pub(in crate::insights::reflection) use bounds::validate as validate_request;
pub(in crate::insights::reflection) use bounds::{page_bytes, request_bytes, result_bytes, scope};

/// No score mutation, fitting or model call occurs here. The timestamp is
/// supplied once by the caller and becomes host-owned saved provenance.
pub(in crate::insights::reflection) fn section(
    input: Inputs<'_, '_>,
    mut request: Section,
    generated_at: String,
    work: &Work<'_>,
) -> Result<Option<SectionResult>> {
    let request_bytes = request_bytes(&mut request, work)?.saturating_add(generated_at.capacity());
    bounds::validate(&request)?;
    let base = bounds::base(&input, work)?.saturating_add(request_bytes);
    let store = storage::Store::open(
        input.root,
        &remaining(work, base.saturating_add(bounds::sources(&input, work)?))?,
    )?;
    let held = base.saturating_add(store.retained_bytes(work)?);
    let sources = storage::Sources {
        history: input.history,
        memory: input.memory,
    };
    if request.draft.is_none() {
        let result = store.get(
            &documents::scope_key(
                &input.definition,
                input.history.period,
                &remaining(work, held.saturating_add(bounds::sources(&input, work)?))?,
            )?,
            request.kind,
            &sources,
            &remaining(work, held)?,
        )?;
        drop(input);
        return Ok(result);
    }
    measured::unchanged(&input, &request, &remaining(work, held)?)?;
    let context = measured::build(
        &input,
        &remaining(
            work,
            held.saturating_sub(bounds::interruptions(&input, work)?),
        )?,
    )?;
    let key = documents::scope_key(
        &input.definition,
        input.history.period,
        &remaining(
            work,
            held.saturating_add(bounds::sources(&input, work)?)
                .saturating_add(reflection::context_size::retained_bytes(&context, work)?),
        )?,
    )?;
    let reference_bytes = bounds::references(&input, work)?;
    let provenance = measured::provenance(
        &input,
        request.model.take(),
        generated_at,
        &remaining(
            work,
            held.saturating_add(bounds::sources(&input, work)?)
                .saturating_add(key.capacity())
                .saturating_add(reflection::context_size::retained_bytes(&context, work)?)
                .saturating_add(reference_bytes),
        )?,
    )?;
    let draft = request.draft.take().ok_or(Error::InvalidRequest)?;
    let saved = store.save(
        &key,
        &sources,
        (draft, provenance),
        &context,
        &remaining(
            work,
            held.saturating_add(key.capacity())
                .saturating_add(reference_bytes)
                .saturating_add(reflection::context_size::retained_bytes(&context, work)?),
        )?,
    )?;
    drop(input);
    Ok(Some(SectionResult {
        state: State::Current,
        saved,
    }))
}

pub(in crate::insights::reflection) fn read(
    input: Inputs<'_, '_>,
    work: &Work<'_>,
) -> Result<Page> {
    adoption::adopt(&input, work)?;
    let base = bounds::base(&input, work)?;
    let context = measured::build(
        &input,
        &remaining(
            work,
            base.saturating_sub(bounds::interruptions(&input, work)?),
        )?,
    )?;
    let store = storage::Store::open(
        input.root,
        &remaining(
            work,
            base.saturating_add(bounds::sources(&input, work)?)
                .saturating_add(reflection::context_size::retained_bytes(&context, work)?),
        )?,
    )?;
    let held = base.saturating_add(store.retained_bytes(work)?);
    let key = documents::scope_key(
        &input.definition,
        input.history.period,
        &remaining(
            work,
            held.saturating_add(bounds::sources(&input, work)?)
                .saturating_add(reflection::context_size::retained_bytes(&context, work)?),
        )?,
    )?;
    let memory_fingerprint = measured::memory_fingerprint(
        &input,
        &remaining(
            work,
            held.saturating_add(input.history.retained_bytes(work)?)
                .saturating_add(key.capacity())
                .saturating_add(reflection::context_size::retained_bytes(&context, work)?),
        )?,
    )?;
    let mut page = Page {
        context,
        memory_fingerprint,
        sections: Vec::new(),
    };
    let held = held.saturating_add(key.capacity());
    for section in &input.definition.sections {
        work.check()?;
        let ReportSection::Builtin {
            id,
            kind,
            enabled: true,
            ..
        } = section
        else {
            continue;
        };
        let previous = page_bytes(&mut page, work)?;
        let child = remaining(
            work,
            held.saturating_add(previous)
                .saturating_add(id.capacity())
                .saturating_add(size_of::<SectionRead>()),
        )?;
        let result = store.get(
            &key,
            *kind,
            &storage::Sources {
                history: input.history,
                memory: input.memory,
            },
            &child,
        )?;
        let mut item = SectionRead {
            id: id.clone(),
            kind: *kind,
            result,
        };
        let extra = bounds::item(&mut item, work)?;
        work.allocation(
            held.saturating_add(bounds::sources(&input, work)?)
                .saturating_add(previous)
                .saturating_add(extra),
        )?;
        page.sections
            .try_reserve_exact(1)
            .map_err(|_| reflection::topics::Error::Budget)?;
        page.sections.push(item);
    }
    work.allocation(
        held.saturating_add(bounds::sources(&input, work)?)
            .saturating_add(page_bytes(&mut page, work)?),
    )?;
    drop(input);
    Ok(page)
}
