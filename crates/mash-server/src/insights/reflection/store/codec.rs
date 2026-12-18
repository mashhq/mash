//! Released defaults and provisional counters on the actual shared Writeup.
use super::{Error, Result, Work};
use crate::insights::chart_metadata::objects::Fields;
use serde::de::DeserializeOwned;
fn invalid() -> Error {
    Error::InvalidReflection("The saved reflection format is unsupported.")
}
fn parsed<'a, T: Deserialize<'a>>(raw: &'a RawValue) -> Result<T> {
    serde_json::from_str(raw.get()).map_err(|_| invalid())
}
fn parsed_fields(raw: &RawValue) -> Result<Fields<'_>> {
    parsed(raw)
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
#[derive(Clone, Copy, PartialEq, Eq)]
pub(in super::super) enum Mode {
    Incoming,
    Stored,
}
fn version(raw: Option<&&RawValue>) -> Result<u32> {
    match raw {
        None => Ok(2),
        // Pydantic Literal[2] accepts numeric 2.0, retaining the integer 2.
        Some(raw) if parsed::<f64>(raw)?.to_bits() == 2.0_f64.to_bits() => Ok(2),
        Some(_) => Err(invalid()),
    }
}
use mash_protocol::insights::reflection::{
    AreaTag, Automation, ProjectShare, Writeup, WriteupKind,
};
use serde::{Deserialize, de::value::MapDeserializer};
use serde_json::value::RawValue;

/// A Pydantic Record is always an object, including every nested record.
/// This walks only actual record-bearing writeup fields; shared typed decoding
/// still owns the field names, enums, scalar types and required members.
fn records(raw: &RawValue, depth: usize, work: &Work<'_>) -> Result<()> {
    work.check()?;
    if depth > 8 {
        return Err(invalid());
    }
    let fields = parsed_fields(raw)?;
    for (name, raw) in fields.0 {
        work.check()?;
        if matches!(
            name.as_str(),
            "period" | "generated_by" | "fix" | "based_on" | "automation"
        ) {
            records(raw, depth + 1, work)?;
        } else if matches!(
            name.as_str(),
            "topics"
                | "areas"
                | "observations"
                | "projects"
                | "frictions"
                | "automations"
                | "questions"
                | "evidence"
                | "tendencies"
                | "actions"
        ) || (name == "chats" && raw.get().starts_with('['))
        {
            for raw in parsed::<Vec<&RawValue>>(raw)? {
                records(raw, depth + 1, work)?;
            }
        }
    }
    Ok(())
}
fn counter(raw: Option<&&RawValue>, work: &Work<'_>, mode: Mode) -> Result<u64> {
    let Some(raw) = raw else {
        return Ok(0);
    };
    // These are provisional model counts. Python accepts signed integers and
    // canonical counting overwrites them before checking/saving the writeup.
    // Preserve that accepted ingress without changing the public u64 wire type.
    if mode == Mode::Incoming && raw.get().starts_with('-') {
        for (index, byte) in raw.get().bytes().enumerate().skip(1) {
            if index % 1024 == 0 {
                work.check()?;
            }
            if !byte.is_ascii_digit() {
                return Err(invalid());
            }
        }
        Ok(0)
    } else {
        parsed(raw)
    }
}
pub(in super::super) fn automation(
    raw: &RawValue,
    work: &Work<'_>,
    mode: Mode,
) -> Result<Automation> {
    work.check()?;
    let mut fields = parsed_fields(raw)?;
    let times = counter(fields.0.get("times"), work, mode)?;
    let chats = counter(fields.0.get("chats"), work, mode)?;
    fields.0.insert(
        "times".into(),
        serde_json::from_str("0").map_err(|_| invalid())?,
    );
    fields.0.insert(
        "chats".into(),
        serde_json::from_str("0").map_err(|_| invalid())?,
    );
    let mut value = Automation::deserialize(MapDeserializer::<_, serde_json::Error>::new(
        fields.0.into_iter(),
    ))
    .map_err(|_| invalid())?;
    value.times = times;
    value.chats = chats;
    Ok(value)
}
pub(in super::super) fn area(raw: &RawValue, work: &Work<'_>, mode: Mode) -> Result<AreaTag> {
    work.check()?;
    let fields = parsed_fields(raw)?;
    if fields
        .0
        .keys()
        .any(|name| !matches!(name.as_str(), "area" | "chats" | "share" | "projects"))
    {
        return Err(invalid());
    }
    let mut projects = Vec::new();
    if let Some(raw) = fields.0.get("projects") {
        for raw in parsed::<Vec<&RawValue>>(raw)? {
            work.check()?;
            let mut fields = parsed_fields(raw)?;
            let chats = counter(Some(fields.0.get("chats").ok_or_else(invalid)?), work, mode)?;
            fields.0.insert(
                "chats".into(),
                serde_json::from_str("0").map_err(|_| invalid())?,
            );
            let mut value = ProjectShare::deserialize(
                MapDeserializer::<_, serde_json::Error>::new(fields.0.into_iter()),
            )
            .map_err(|_| invalid())?;
            value.chats = chats;
            projects
                .try_reserve(1)
                .map_err(|_| super::topics::Error::Budget)?;
            projects.push(value);
        }
    }
    Ok(AreaTag {
        area: required(&fields, "area")?,
        chats: required(&fields, "chats")?,
        share: optional(&fields, "share")?,
        projects,
    })
}

pub(in super::super) fn decode_writeup(
    raw: &RawValue,
    work: &Work<'_>,
    mode: Mode,
) -> Result<Writeup> {
    super::saved::admit(raw.get().as_bytes(), work)?;
    records(raw, 0, work)?;
    let fields = parsed_fields(raw)?;
    for name in fields.0.keys() {
        if !matches!(
            name.as_str(),
            "kind"
                | "format_version"
                | "period"
                | "source_revision"
                | "generated_by"
                | "generated_at"
                | "headline"
                | "summary"
                | "topics"
                | "areas"
                | "observations"
                | "projects"
                | "frictions"
                | "automations"
                | "questions"
                | "time_pattern"
                | "time_pattern_icon"
        ) {
            return Err(invalid());
        }
    }
    let mut automations = Vec::new();
    for raw in parsed::<Vec<&RawValue>>(fields.0.get("automations").ok_or_else(invalid)?)? {
        automations
            .try_reserve(1)
            .map_err(|_| super::topics::Error::Budget)?;
        automations.push(automation(raw, work, mode)?);
    }
    let mut areas = Vec::new();
    for raw in parsed::<Vec<&RawValue>>(fields.0.get("areas").ok_or_else(invalid)?)? {
        areas
            .try_reserve(1)
            .map_err(|_| super::topics::Error::Budget)?;
        areas.push(area(raw, work, mode)?);
    }
    let value = Writeup {
        kind: fields
            .0
            .get("kind")
            .map(|raw| parsed(raw))
            .transpose()?
            .unwrap_or(WriteupKind::Reflection),
        format_version: version(fields.0.get("format_version"))?,
        period: required(&fields, "period")?,
        source_revision: required(&fields, "source_revision")?,
        generated_by: required(&fields, "generated_by")?,
        generated_at: required(&fields, "generated_at")?,
        headline: required(&fields, "headline")?,
        summary: required(&fields, "summary")?,
        topics: required(&fields, "topics")?,
        areas,
        observations: required(&fields, "observations")?,
        projects: required(&fields, "projects")?,
        frictions: required(&fields, "frictions")?,
        automations,
        questions: required(&fields, "questions")?,
        time_pattern: optional(&fields, "time_pattern")?,
        time_pattern_icon: optional(&fields, "time_pattern_icon")?,
    };
    super::writeup_shape(&value, work)?;
    Ok(value)
}
