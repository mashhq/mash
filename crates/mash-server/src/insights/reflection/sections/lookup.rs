//! Bounded literal lookups over exactly the canonical citable period dialogue.
mod bounds;
mod literal;
#[cfg(test)]
mod tests;
mod window;

use super::super::{
    self as reflection, Work,
    history::{Dialogue, PeriodHistory},
};
use mash_protocol::insights::document_sections::{Lookup, LookupResult};
use std::collections::BTreeMap;

const MAX_MESSAGES: usize = 13;
const MAX_TEXT: usize = 6000;
type Ordered<'a, 'data> = BTreeMap<(&'data str, &'data str, i64, usize), &'a Dialogue<'data>>;

/// No definition, uploaded dataset or path can acquire authority here. The
/// parent supplies the actual already-authorized and masked period history.
pub(in crate::insights::reflection) struct Request {
    pub lookup: Lookup,
    pub expected_source_revision: String,
    pub expected_history_fingerprint: String,
}

#[derive(Debug)]
pub(in crate::insights::reflection) enum Error {
    History(reflection::Error),
    InvalidRequest,
    EvidenceChanged,
}
pub(in crate::insights::reflection) type Result<T> = std::result::Result<T, Error>;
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
impl std::fmt::Display for Error {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::History(error) => error.fmt(formatter),
            Self::InvalidRequest => formatter.write_str("The report lookup is invalid."),
            Self::EvidenceChanged => formatter
                .write_str("The report's evidence changed. Reload before generating again."),
        }
    }
}
pub(in crate::insights::reflection) use bounds::{request_bytes, response_bytes};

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

fn ordered<'a, 'data>(
    history: &'a PeriodHistory<'data>,
    work: &Work<'_>,
) -> Result<Ordered<'a, 'data>> {
    let mut ordered = BTreeMap::new();
    for (index, row) in history.dataset.messages.iter().enumerate() {
        work.check()?;
        let key = (
            row.source_id.as_str(),
            row.chat_id.as_str(),
            row.id.as_str(),
        );
        if let Some(dialogue) = history.messages.get(&key) {
            // Original stable ordering remains explicit even though canonical
            // Dataset identity already refuses duplicate chat ordinals.
            ordered.insert((key.0, key.1, row.ordinal, index), dialogue);
        }
    }
    if ordered.len() != history.messages.len() {
        return Err(reflection::Error::InvalidDataset(
            "period messages are absent from canonical input",
        )
        .into());
    }
    Ok(ordered)
}

pub(in crate::insights::reflection) fn execute(
    history: &PeriodHistory<'_>,
    mut request: Request,
    work: &Work<'_>,
) -> Result<LookupResult> {
    let history_bytes = history.retained_bytes(work)?;
    let request_size = request_bytes(&request, &remaining(work, history_bytes)?)?;
    bounds::validate(
        &mut request.lookup,
        &remaining(work, history_bytes.saturating_add(request_size))?,
    )?;
    // Released mismatch ordering: source revision precedes history hashing.
    if request.expected_source_revision != history.dataset.source_revision
        || request.expected_history_fingerprint
            != history.fingerprint(&remaining(work, request_size)?)?
    {
        return Err(Error::EvidenceChanged);
    }
    // Include a fixed root plus node/split workspace for these concrete
    // borrowed tuple keys; a one-entry B-tree still allocates a whole node.
    let ordered_size = size_of::<Ordered<'_, '_>>()
        .saturating_add(1024)
        .saturating_add(history.messages.len().saturating_mul(512));
    let held = history_bytes
        .saturating_add(request_size)
        .saturating_add(ordered_size);
    let child = remaining(work, held)?;
    let rows = ordered(history, &child)?;
    let answer = match &request.lookup {
        Lookup::ReadChat {
            source_id,
            chat_id,
            message_id,
        } => window::read(&rows, source_id, chat_id, message_id.as_deref(), &child)?,
        Lookup::Search { query, by } => literal::search(&rows, query, *by, &child)?,
    };
    child.allocation(response_bytes(&answer, &child)?)?;
    drop(rows);
    drop(request);
    Ok(answer)
}
