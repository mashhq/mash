//! Pure preparation of already-authorized, masked canonical analytical data.
//! Dataset identities are checked for joins, never interpreted as authorization.
mod ack;
#[cfg(test)]
mod budget_tests;
pub(in crate::insights::analysis) mod clean;
mod finish;
mod footprint;
pub(in crate::insights) mod identity;
pub(in crate::insights) mod notices;
pub(in crate::insights) mod phrases;
#[cfg(test)]
mod primitive_tests;
pub(in crate::insights) mod python;
#[cfg(test)]
mod reference_tests;
mod select;
#[cfg(test)]
mod tests;

/// The same released float millisecond bounds used by preparation. Source
/// pushdown can use their ceil without excluding a boundary row prematurely.
pub(crate) use select::bound as date_bound;

use super::topics::{Error, Work};
use mash_protocol::{
    analytics::{Dataset, QueryScope, Source},
    insights::analysis::{
        Coverage, Guidance, Options, PreparationChanges, PreparedUnit, Text, Unit,
    },
};
use std::collections::BTreeMap;

#[derive(Debug)]
pub(crate) enum Failure {
    Work(Error),
    InvalidDataset(&'static str),
    UnknownSelection,
    InvalidOptions(&'static str),
    AnalysisBudget(String),
}
impl From<Error> for Failure {
    fn from(error: Error) -> Self {
        Self::Work(error)
    }
}
type Result<T> = std::result::Result<T, Failure>;
type Key<'a> = (&'a str, &'a str, Option<&'a str>);
#[derive(Clone, Copy)]
struct Message<'a> {
    row: &'a mash_protocol::analytics::Message,
    content: &'a str,
}

/// Internal stage output using the actual public data leaves. The service
/// supplies authority independently; no new public request/result schema.
pub(crate) struct Prepared {
    pub(crate) source_revision: String,
    pub(crate) scope: Option<QueryScope>,
    pub(crate) excluded_undated_messages: u64,
    pub(crate) excluded_automated_messages: u64,
    pub(crate) sources: Vec<Source>,
    pub(crate) warnings: Vec<String>,
    pub(crate) unit: Unit,
    pub(crate) text: Text,
    pub(crate) coverage: Coverage,
    pub(crate) units: Vec<PreparedUnit>,
    pub(crate) preparation_changes: PreparationChanges,
    pub(crate) guidance: Vec<Guidance>,
    pub(crate) acknowledgement_excluded: Vec<PreparedUnit>,
}

impl Prepared {
    pub(super) fn into_preview(self) -> mash_protocol::insights::analysis_result::Result {
        mash_protocol::insights::analysis_result::Result::Preview {
            source_revision: self.source_revision,
            scope: self.scope,
            excluded_undated_messages: self.excluded_undated_messages,
            excluded_automated_messages: self.excluded_automated_messages,
            unit: self.unit,
            text: self.text,
            coverage: self.coverage,
            sources: self.sources,
            warnings: self.warnings,
            preparation_changes: self.preparation_changes,
        }
    }

    /// Encode through the actual shared response type, not a second wire model.
    pub(crate) fn into_result(self) -> mash_protocol::insights::analysis_result::Result {
        mash_protocol::insights::analysis_result::Result::Prepare {
            source_revision: self.source_revision,
            scope: self.scope,
            excluded_undated_messages: self.excluded_undated_messages,
            excluded_automated_messages: self.excluded_automated_messages,
            sources: self.sources,
            warnings: self.warnings,
            unit: self.unit,
            text: self.text,
            coverage: self.coverage,
            units: self.units,
            preparation_changes: self.preparation_changes,
            guidance: self.guidance,
            acknowledgement_excluded: self.acknowledgement_excluded,
        }
    }
}

pub(crate) fn prepare(data: &Dataset, options: &Options, work: &Work<'_>) -> Result<Prepared> {
    work.check()?;
    let baseline = footprint::input(data, options, work)?;
    if options
        .time_zone
        .as_ref()
        .is_some_and(|zone| !mash_model::platform::time_zone::is_time_zone(zone))
    {
        return Err(Failure::InvalidOptions(
            "analysis requires a canonical IANA time zone",
        ));
    }
    identity::validate(data, work)?;
    let selected = select::select(data, options, work)?;
    let baseline = footprint::output(&selected, baseline, work)?;
    let mut eligible: BTreeMap<_, _> = selected
        .messages
        .iter()
        .filter(|(_, rows)| select::eligible(rows))
        .map(|(key, rows)| (*key, rows.clone()))
        .collect();
    let empty_units = selected.messages.len() - eligible.len();
    let originals: BTreeMap<_, _> = eligible
        .iter()
        .map(|(key, rows)| (*key, select::contents(rows)))
        .collect();
    let mut excluded = Vec::new();
    let mut acknowledgement_messages = 0;
    if options.controls.acknowledgement_mode
        == mash_protocol::insights::analysis::AcknowledgementMode::Exclude
    {
        for (key, rows) in &mut eligible {
            work.check()?;
            let before = rows.len();
            let mut kept = Vec::new();
            for message in rows.drain(..) {
                if !ack::is_ack(message.content, work)? {
                    kept.push(message);
                }
            }
            *rows = kept;
            acknowledgement_messages += (before - rows.len()) as u64;
            if !select::eligible(rows) {
                excluded.push(finish::unit(
                    *key,
                    &selected.messages[key],
                    String::new(),
                    selected.chats[&(key.0, key.1)],
                    Vec::new(),
                    options,
                    work,
                )?);
            }
        }
        eligible.retain(|_, rows| select::eligible(rows));
    }
    let (mut contents, mut changes) = clean::clean(&eligible, &options.controls, work)?;
    changes.acknowledgement_messages = acknowledgement_messages;
    let context = if options.controls.acknowledgement_mode
        == mash_protocol::insights::analysis::AcknowledgementMode::Context
    {
        ack::contextualize(&mut contents, &eligible, &mut changes, baseline, work)?
    } else {
        BTreeMap::new()
    };
    changes.affected_units = originals
        .iter()
        .filter(|(key, text)| contents.get(*key).is_none_or(|content| content != *text))
        .count() as u64;
    let cleaned_empty = contents.values().filter(|text| python::blank(text)).count();
    eligible.retain(|key, _| !python::blank(&contents[key]));
    finish::finish(
        data,
        options,
        work,
        &selected,
        &eligible,
        contents,
        context,
        changes,
        excluded,
        empty_units as u64,
        cleaned_empty as u64,
    )
}
