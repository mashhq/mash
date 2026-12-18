//! Released written-section bytes use shared leaves and reflection codecs.
use super::{StorageError as Error, StorageResult as Result, Work};
use crate::insights::{
    chart_metadata::objects::Fields,
    reflection::{period, store, topics},
};
use mash_protocol::insights::{
    document_sections::{Draft, Provenance, ReportSectionKind as Kind, Saved},
    reflection::{AreaTag, Automation},
};
use serde::de::DeserializeOwned;
use serde_json::value::RawValue;

fn invalid() -> Error {
    Error::Invalid("The saved section cannot be read.")
}
fn parsed<'a, T: serde::Deserialize<'a>>(raw: &'a RawValue) -> Result<T> {
    serde_json::from_str(raw.get()).map_err(|_| invalid())
}
fn required<T: DeserializeOwned>(fields: &Fields<'_>, name: &str) -> Result<T> {
    parsed(fields.0.get(name).ok_or_else(invalid)?)
}
fn optional<T: DeserializeOwned>(fields: &Fields<'_>, name: &str) -> Result<Option<T>> {
    fields
        .0
        .get(name)
        .map(|raw| parsed(raw))
        .transpose()
        .map(Option::flatten)
}

pub(super) fn decode(raw: &[u8], work: &Work<'_>) -> Result<Saved> {
    store::admit(raw, work)?;
    let raw: &RawValue = serde_json::from_slice(raw).map_err(|_| invalid())?;
    let fields: Fields<'_> = parsed(raw)?;
    if fields.0.keys().any(|name| {
        !matches!(
            name.as_str(),
            "format_version"
                | "scope_key"
                | "provenance"
                | "content"
                | "history_fingerprint"
                | "chats"
                | "records"
                | "memory_fingerprint"
        )
    }) {
        return Err(invalid());
    }
    if fields.0.get("format_version").is_some_and(|raw| {
        raw.get() != "true"
            && !parsed::<f64>(raw).is_ok_and(|number| number.to_bits() == 1.0_f64.to_bits())
    }) {
        return Err(invalid());
    }
    let provenance: Provenance = required(&fields, "provenance")?;
    period::resolve(&provenance.period, work)?;
    let content = draft(
        fields.0.get("content").ok_or_else(invalid)?,
        work,
        store::Mode::Stored,
    )?;
    Ok(Saved {
        format_version: 1,
        scope_key: required(&fields, "scope_key")?,
        provenance,
        content,
        history_fingerprint: required(&fields, "history_fingerprint")?,
        chats: required(&fields, "chats")?,
        records: required(&fields, "records")?,
        // Nullable is not optional in the released saved-section record.
        memory_fingerprint: required(&fields, "memory_fingerprint")?,
    })
}

fn areas(raw: &RawValue, work: &Work<'_>, mode: store::Mode) -> Result<Vec<AreaTag>> {
    let mut values = Vec::new();
    for raw in parsed::<Vec<&RawValue>>(raw)? {
        work.check()?;
        values
            .try_reserve_exact(1)
            .map_err(|_| topics::Error::Budget)?;
        values.push(store::area(raw, work, mode)?);
    }
    Ok(values)
}
fn automations(raw: &RawValue, work: &Work<'_>, mode: store::Mode) -> Result<Vec<Automation>> {
    let mut values = Vec::new();
    for raw in parsed::<Vec<&RawValue>>(raw)? {
        work.check()?;
        values
            .try_reserve_exact(1)
            .map_err(|_| topics::Error::Budget)?;
        let value = store::automation(raw, work, mode)?;
        if value.based_on.n == 0 {
            return Err(invalid());
        }
        values.push(value);
    }
    Ok(values)
}

pub(in crate::insights::reflection) fn incoming_draft(
    raw: &RawValue,
    work: &Work<'_>,
) -> Result<Draft> {
    store::records(raw, work, 0)?;
    draft(raw, work, store::Mode::Incoming)
}

fn draft(raw: &RawValue, work: &Work<'_>, mode: store::Mode) -> Result<Draft> {
    work.check()?;
    let fields: Fields<'_> = parsed(raw)?;
    let kind: Kind = required(&fields, "kind")?;
    let names: &[&str] = match kind {
        Kind::Summary => &["headline", "summary"],
        Kind::Topics => &["topics"],
        Kind::Priorities => &["areas"],
        Kind::Observations => &["observations"],
        Kind::Projects => &["projects"],
        Kind::Friction => &["frictions"],
        Kind::Automations => &["automations"],
        Kind::Questions => &["questions"],
        Kind::TimePattern => &["time_pattern", "time_pattern_icon"],
        _ => return Err(invalid()),
    };
    if fields
        .0
        .keys()
        .any(|name| name != "kind" && !names.contains(&name.as_str()))
    {
        return Err(invalid());
    }
    match kind {
        Kind::Summary => Ok(Draft::Summary {
            headline: required(&fields, "headline")?,
            summary: required(&fields, "summary")?,
        }),
        Kind::Topics => Ok(Draft::Topics {
            topics: required(&fields, "topics")?,
        }),
        Kind::Priorities => Ok(Draft::Priorities {
            areas: areas(fields.0.get("areas").ok_or_else(invalid)?, work, mode)?,
        }),
        Kind::Observations => Ok(Draft::Observations {
            observations: required(&fields, "observations")?,
        }),
        Kind::Projects => Ok(Draft::Projects {
            projects: required(&fields, "projects")?,
        }),
        Kind::Friction => Ok(Draft::Friction {
            frictions: required(&fields, "frictions")?,
        }),
        Kind::Automations => Ok(Draft::Automations {
            automations: automations(fields.0.get("automations").ok_or_else(invalid)?, work, mode)?,
        }),
        Kind::Questions => Ok(Draft::Questions {
            questions: required(&fields, "questions")?,
        }),
        Kind::TimePattern => Ok(Draft::TimePattern {
            time_pattern: required(&fields, "time_pattern")?,
            time_pattern_icon: optional(&fields, "time_pattern_icon")?,
        }),
        _ => Err(invalid()),
    }
}
