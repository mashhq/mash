//! Calendar dates and released scope identity, with Python's fold-zero midnight.
use super::{Definition, Result, SavedDocument, Work, bounds, invalid, shape, topics};
use crate::insights::reflection::period::{self, Resolved};
use jiff::{
    Timestamp, ToSpan,
    civil::Date,
    tz::{AmbiguousOffset, TimeZone},
};
use mash_protocol::insights::{
    documents::{DateRange, MonthPreset, PreparedDocument, Scope},
    reflection::Period,
};
use serde::Serialize;
use sha2::{Digest, Sha256};
use std::fmt::Write as _;

fn calendar_error(_: jiff::Error) -> super::Error {
    invalid("The calendar period is outside supported years 1 to 9999.")
}

pub(in crate::insights) fn resolve(
    value: &DateRange,
    zone: &str,
    now: Timestamp,
    work: &Work<'_>,
) -> Result<Resolved> {
    work.check()?;
    shape::range(value)?;
    if !mash_model::platform::time_zone::is_time_zone(zone) {
        return Err(invalid("Choose a known IANA time zone."));
    }
    let input = size_of::<DateRange>()
        .saturating_add(zone.len())
        .saturating_add(match value {
            DateRange::Month { month, .. } => month.as_ref().map_or(0, String::capacity),
            DateRange::Fixed { start, through } => {
                start.capacity().saturating_add(through.capacity())
            }
            DateRange::Rolling { .. } => 0,
        });
    // Keep the borrowed range and the first zone alive while the shared
    // resolver admits its own period strings, zone and offset-fingerprint work.
    let held = input.saturating_add(1024 * 1024);
    work.allocation(held)?;
    let child = Work {
        max_bytes: work
            .max_bytes
            .checked_sub(held)
            .ok_or(topics::Error::Budget)?,
        ..*work
    };
    let time_zone = TimeZone::get(zone).map_err(calendar_error)?;
    let today = time_zone.to_datetime(now).date();
    let (start, end) = match value {
        DateRange::Month { month, offset } => {
            let start = if let Some(month) = month {
                shape::date(month)?
            } else {
                Date::new(today.year(), today.month(), 1)
                    .map_err(calendar_error)?
                    .checked_add(offset.months())
                    .map_err(calendar_error)?
            };
            (start, start.checked_add(1.month()).map_err(calendar_error)?)
        }
        DateRange::Fixed { start, through } => (
            shape::date(start)?,
            shape::date(through)?
                .checked_add(1.day())
                .map_err(calendar_error)?,
        ),
        DateRange::Rolling { days } => (
            today
                .checked_sub((i64::from(*days) - 1).days())
                .map_err(calendar_error)?,
            today.checked_add(1.day()).map_err(calendar_error)?,
        ),
    };
    if !(1..=9999).contains(&start.year()) || !(1..=9999).contains(&end.year()) {
        return Err(invalid("The calendar period is outside years 1 to 9999."));
    }
    let value = Period {
        start: midnight(start, &time_zone),
        end: midnight(end, &time_zone),
        time_zone: zone.into(),
    };
    Ok(period::resolve(&value, &child)?)
}

fn midnight(date: Date, zone: &TimeZone) -> String {
    // ZoneInfo attaches fold=0 to the ORIGINAL civil midnight, even inside a
    // gap. Keep that offset and text rather than Jiff's normalized Zoned time.
    let offset = match zone.to_ambiguous_timestamp(date.at(0, 0, 0, 0)).offset() {
        AmbiguousOffset::Unambiguous { offset } => offset,
        AmbiguousOffset::Gap { before, .. } | AmbiguousOffset::Fold { before, .. } => before,
    }
    .seconds();
    let sign = if offset < 0 { '-' } else { '+' };
    let seconds = offset.unsigned_abs();
    let mut value = format!(
        "{date}T00:00:00{sign}{:02}:{:02}",
        seconds / 3600,
        seconds / 60 % 60
    );
    if seconds % 60 != 0 {
        let _ = write!(value, ":{:02}", seconds % 60);
    }
    value
}

#[derive(Serialize)]
pub(super) struct Identity<'a> {
    // Alphabetical order matches orjson OPT_SORT_KEYS. Include absent topics
    // and subjects: the canonical key bytes are frozen, so the retired
    // annotation filters stay in the identity as nulls (the wire Scope no
    // longer carries them, so they are always empty here).
    agents: &'a Option<Vec<mash_model::provider::Provider>>,
    exclude_subagents: bool,
    exporters: &'a Option<Vec<String>>,
    nodes: &'a Option<Vec<String>>,
    projects: &'a Option<Vec<String>>,
    sources: &'a Option<Vec<String>>,
    subjects: &'a Option<Vec<String>>,
    topics: &'a Option<Vec<String>>,
}
impl<'a> From<&'a Scope> for Identity<'a> {
    fn from(value: &'a Scope) -> Self {
        Self {
            agents: &value.agents,
            exclude_subagents: value.exclude_subagents,
            exporters: &value.exporters,
            nodes: &value.nodes,
            projects: &value.projects,
            sources: &value.sources,
            subjects: &None,
            topics: &None,
        }
    }
}
fn hex(digest: &[u8]) -> String {
    let mut value = String::with_capacity(digest.len() * 2);
    for byte in digest {
        let _ = write!(value, "{byte:02x}");
    }
    value
}

/// Input must be a validated canonical Definition (returned by Store/prepare).
pub(in crate::insights) fn scope_key(
    value: &Definition,
    period: &Resolved,
    work: &Work<'_>,
) -> Result<String> {
    work.allocation(
        bounds::definition(value, work)?
            .saturating_add(1024 * 1024)
            .saturating_add(period.identity.iter().map(String::capacity).sum::<usize>()),
    )?;
    let mut digest = Sha256::new();
    crate::insights::reflection::hash_json(
        &mut digest,
        &(Identity::from(&value.scope), &period.identity),
        work,
    )?;
    Ok(hex(&digest.finalize()))
}

/// Own the already selected definition; never read history or write storage.
pub(in crate::insights) fn prepare(
    mut report: SavedDocument,
    now: Timestamp,
    work: &Work<'_>,
) -> Result<PreparedDocument> {
    let held = bounds::saved(&report, work)?;
    let child = Work {
        max_bytes: work
            .max_bytes
            .checked_sub(held)
            .ok_or(topics::Error::Budget)?,
        ..*work
    };
    shape::canonical(&mut report.definition, &child)?;
    let period = resolve(
        &report.definition.period,
        &report.definition.time_zone,
        now,
        &child,
    )?;
    let key = scope_key(&report.definition, &period, work)?;
    work.allocation(
        held.saturating_add(key.capacity())
            .saturating_add(1024 * 1024),
    )?;
    Ok(PreparedDocument {
        report,
        period: period.original,
        scope_key: key,
        preset: None,
    })
}

pub(in crate::insights) fn month(
    preset: &MonthPreset,
    now: Timestamp,
    work: &Work<'_>,
) -> Result<PreparedDocument> {
    work.allocation(
        preset
            .month
            .capacity()
            .saturating_add(preset.time_zone.capacity())
            .saturating_mul(2)
            .saturating_add(1024 * 1024),
    )?;
    let report = SavedDocument {
        format_version: 1,
        id: String::new(),
        revision: 1,
        created_at: String::new(),
        updated_at: String::new(),
        definition: Definition {
            name: "Your month".into(),
            scope: Scope::default(),
            time_zone: preset.time_zone.clone(),
            period: DateRange::Month {
                month: Some(preset.month.clone()),
                offset: -1,
            },
            sections: mash_protocol::insights::documents::month_sections(),
        },
    };
    let mut prepared = prepare(report, now, work)?;
    prepared.report.id = hex(&Sha256::digest(
        format!("month-preset-v1:{}", prepared.scope_key).as_bytes(),
    ))[..32]
        .into();
    prepared
        .report
        .created_at
        .clone_from(&prepared.period.start);
    prepared
        .report
        .updated_at
        .clone_from(&prepared.period.start);
    prepared.preset = Some(preset.clone());
    work.allocation(bounds::saved(&prepared.report, work)?.saturating_add(1024 * 1024))?;
    Ok(prepared)
}
