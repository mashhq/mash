//! Definition-only full reports; authenticated history and section runs live elsewhere.
use super::{Work, topics};
use mash_protocol::insights::documents::{Definition, SavedDocument};

mod bounds;
mod calendar;
mod files;
mod records;
pub(in crate::insights) mod service;
mod shape;
mod store;
#[cfg(test)]
mod tests;
pub(in crate::insights) use calendar::{month, prepare, resolve, scope_key};
pub(in crate::insights) use store::Store;

const MAX_BYTES: usize = 4 * 1024 * 1024;

#[derive(Debug)]
pub(in crate::insights) enum Error {
    Store(super::Error),
    Period(crate::insights::reflection::Error),
    UpgradeRequired,
}
pub(in crate::insights) type Result<T> = std::result::Result<T, Error>;
impl From<super::Error> for Error {
    fn from(error: super::Error) -> Self {
        Self::Store(error)
    }
}
impl From<topics::Error> for Error {
    fn from(error: topics::Error) -> Self {
        Self::Store(super::Error::Work(error))
    }
}
impl From<std::io::Error> for Error {
    fn from(error: std::io::Error) -> Self {
        Self::Store(super::Error::Io(error))
    }
}
impl From<crate::insights::reflection::Error> for Error {
    fn from(error: crate::insights::reflection::Error) -> Self {
        Self::Period(error)
    }
}
fn invalid(reason: &'static str) -> Error {
    super::Error::InvalidDefinition(reason).into()
}

pub(in crate::insights) fn definition_bytes(value: &Definition, work: &Work<'_>) -> Result<usize> {
    bounds::definition(value, work)
}

/// Document execution and definition storage validate the same shared schema.
pub(in crate::insights) fn decode_definition(
    raw: &serde_json::value::RawValue,
    work: &Work<'_>,
) -> Result<Definition> {
    records::definition(raw, work)?;
    let mut definition: Definition =
        serde_json::from_str(raw.get()).map_err(|_| invalid("Invalid document definition."))?;
    definition_bytes(&definition, work)?;
    shape::canonical(&mut definition, work)?;
    Ok(definition)
}
pub(in crate::insights) fn retained_bytes(value: &SavedDocument, work: &Work<'_>) -> Result<usize> {
    bounds::saved(value, work)
}

pub(in crate::insights) fn prepared_bytes(
    value: &mash_protocol::insights::documents::PreparedDocument,
    work: &Work<'_>,
) -> Result<usize> {
    let bytes = bounds::saved(&value.report, work)?
        .saturating_sub(size_of::<SavedDocument>())
        .saturating_add(size_of::<
            mash_protocol::insights::documents::PreparedDocument,
        >())
        .saturating_add(value.scope_key.capacity())
        .saturating_add(value.period.start.capacity())
        .saturating_add(value.period.end.capacity())
        .saturating_add(value.period.time_zone.capacity());
    let bytes = value.preset.as_ref().map_or(bytes, |preset| {
        bytes
            .saturating_add(preset.month.capacity())
            .saturating_add(preset.time_zone.capacity())
    });
    work.allocation(bytes)?;
    Ok(bytes)
}
pub(in crate::insights) fn require_question_periods(
    value: &Definition,
    accepted: bool,
) -> Result<()> {
    use mash_protocol::insights::documents::{QuestionPeriod, ReportSection};
    if !accepted
        && value.sections.iter().any(|section| {
            matches!(
                section,
                ReportSection::Question {
                    period: QuestionPeriod::AllHistory,
                    ..
                }
            )
        })
    {
        return Err(Error::UpgradeRequired);
    }
    Ok(())
}

/// Shape at the request boundary; storage retains its separate error ordering.
pub(in crate::insights) fn validate(
    value: &mash_protocol::insights::documents::Action,
    work: &Work<'_>,
) -> Result<()> {
    use mash_protocol::insights::documents::Action;
    work.check()?;
    let (id, revision) = match value {
        Action::List => return Ok(()),
        Action::Month { preset } => {
            let date = shape::date(&preset.month)?;
            if date.day() != 1 || !mash_model::platform::time_zone::is_time_zone(&preset.time_zone)
            {
                return Err(invalid(
                    "Choose a named calendar month and known IANA zone.",
                ));
            }
            return Ok(());
        }
        Action::Get { id } => (id, None),
        Action::Prepare {
            id,
            expected_revision,
        }
        | Action::Delete {
            id,
            expected_revision,
        } => (id, Some(*expected_revision)),
        Action::Save {
            definition,
            id,
            expected_revision,
        } => {
            if id.is_some() != expected_revision.is_some() {
                return Err(super::Error::Revision.into());
            }
            definition_bytes(definition, work)?;
            shape::definition(definition, work)?;
            let Some(id) = id else { return Ok(()) };
            (id, *expected_revision)
        }
        Action::Duplicate {
            id,
            expected_revision,
            name,
        } => {
            if !(1..=160).contains(&name.chars().take(161).count()) {
                return Err(invalid("Report names need one to 160 characters."));
            }
            (id, Some(*expected_revision))
        }
    };
    super::files::path(std::path::Path::new(""), id)?;
    if revision == Some(0) {
        return Err(super::Error::Revision.into());
    }
    Ok(())
}
