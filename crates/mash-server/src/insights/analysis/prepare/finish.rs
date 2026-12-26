//! Stable identities, calendar support, seeded sampling, and coverage.
use super::{Failure, Key, Message, Prepared, Result, Work, ack, select::Corpus};
use mash_protocol::{
    analytics::{Chat, Dataset, Memory},
    insights::analysis::{Coverage, Guidance, Options, PreparationChanges, PreparedUnit, UnitRef},
};
use serde::Serialize;
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write;

fn encoded(value: &impl Serialize) -> Result<Vec<u8>> {
    serde_json::to_vec(value)
        .map_err(|_| Failure::InvalidDataset("Unencodable analytical identity."))
}
fn fingerprint(value: &impl Serialize) -> Result<String> {
    let mut output = String::with_capacity(64);
    for byte in Sha256::digest(encoded(value)?) {
        write!(output, "{byte:02x}").map_err(|_| super::Error::Budget)?;
    }
    Ok(output)
}

fn day(timestamp: i64, options: &Options) -> Result<i64> {
    let fallback = || {
        timestamp
            .div_euclid(86_400_000)
            .checked_mul(86_400_000)
            .ok_or(Failure::InvalidDataset(
                "Calendar day is outside the result integer range.",
            ))
    };
    let Some(name) = options.time_zone.as_deref().filter(|name| *name != "UTC") else {
        return fallback();
    };
    let zone = jiff::tz::TimeZone::get(name)
        .map_err(|_| Failure::InvalidOptions("unknown analysis time zone"))?;
    let Ok(timestamp) = jiff::Timestamp::from_millisecond(timestamp) else {
        return fallback();
    };
    let date = timestamp.to_zoned_datetime(zone.clone()).date();
    if !(1..=9999).contains(&date.year()) {
        return fallback();
    }
    zone.to_zoned_datetime(date.at(0, 0, 0, 0))
        .map(|start| start.timestamp().as_millisecond())
        .or_else(|_| fallback())
}

#[derive(Serialize)]
#[serde(untagged)]
enum Payload<'a> {
    Plain((&'a UnitRef, &'a str)),
    Context((&'a UnitRef, &'a str, &'a [UnitRef])),
}

pub(super) fn unit(
    key: Key<'_>,
    rows: &[Message<'_>],
    content: String,
    chat: &Chat,
    context_refs: Vec<UnitRef>,
    options: &Options,
    work: &Work<'_>,
) -> Result<PreparedUnit> {
    work.check()?;
    let reference = ack::reference(key);
    let payload = if context_refs.is_empty() {
        Payload::Plain((&reference, &content))
    } else {
        Payload::Context((&reference, &content, &context_refs))
    };
    let fingerprint = fingerprint(&payload)?;
    let mut timestamps = BTreeSet::new();
    for row in rows {
        work.check()?;
        if let Some(timestamp) = row.row.created_at {
            timestamps.insert(day(timestamp, options)?);
        }
    }
    Ok(PreparedUnit {
        reference,
        title: chat
            .title
            .as_ref()
            .filter(|title| !title.is_empty())
            .unwrap_or(&chat.id)
            .clone(),
        content,
        fingerprint,
        timestamps: timestamps.into_iter().collect(),
        first_message_id: rows
            .iter()
            .min_by_key(|row| row.row.ordinal)
            .map(|row| row.row.id.clone()),
        project: chat.project.clone(),
        context_refs,
    })
}

/// A saved memory as a unit: the body as authored, stamped with the day it
/// was recorded. Memories bypass the dialogue cleaning and acknowledgement
/// stages — they are curated text, not conversation.
fn memory_unit(memory: &Memory, options: &Options) -> Result<PreparedUnit> {
    let reference = UnitRef {
        source_id: memory.source_id.clone(),
        chat_id: memory.id.clone(),
        turn_id: None,
        memory_id: Some(memory.id.clone()),
    };
    let fingerprint = fingerprint(&Payload::Plain((&reference, &memory.body)))?;
    let title = memory
        .body
        .lines()
        .map(str::trim)
        .find(|line| !line.is_empty())
        .map(|line| line.chars().take(80).collect::<String>())
        .unwrap_or_else(|| "Saved memory".to_owned());
    Ok(PreparedUnit {
        reference,
        title,
        content: memory.body.clone(),
        fingerprint,
        timestamps: vec![day(memory.recorded_at, options)?],
        first_message_id: None,
        project: None,
        context_refs: Vec::new(),
    })
}

fn guidance(options: &Options, work: &Work<'_>) -> Result<Vec<Guidance>> {
    let mut texts = Vec::new();
    if let Some(focus) = &options.controls.focus {
        texts.push(("focus".to_owned(), focus.description.as_str()));
    }
    for category in &options.controls.categories {
        texts.push((
            format!("category:{}:description", category.id),
            category.description.as_str(),
        ));
        texts.extend(category.examples.iter().enumerate().map(|(index, text)| {
            (
                format!("category:{}:example:{index}", category.id),
                text.as_str(),
            )
        }));
    }
    texts
        .into_iter()
        .map(|(key, content)| {
            work.check()?;
            let fingerprint = format!("guidance:{}", fingerprint(&(&key, content))?);
            Ok(Guidance {
                key,
                content: content.to_owned(),
                fingerprint,
            })
        })
        .collect()
}

#[expect(
    clippy::too_many_arguments,
    reason = "private stage consumes concrete preparation state without a second public model"
)]
pub(super) fn finish<'a>(
    data: &Dataset,
    options: &Options,
    work: &Work<'_>,
    selected: &Corpus<'a>,
    eligible: &BTreeMap<Key<'a>, Vec<Message<'a>>>,
    mut contents: BTreeMap<Key<'a>, String>,
    mut borrowed: BTreeMap<Key<'a>, Vec<UnitRef>>,
    changes: PreparationChanges,
    mut excluded: Vec<PreparedUnit>,
    empty_units: u64,
    cleaned_empty_units: u64,
) -> Result<Prepared> {
    let mut keys: Vec<_> = eligible
        .keys()
        .map(|key| Ok((*key, encoded(key)?)))
        .collect::<Result<_>>()?;
    keys.sort_by(|left, right| left.1.cmp(&right.1));
    if options
        .sample_size
        .is_some_and(|size| keys.len() > size as usize)
    {
        let mut ranked: Vec<_> = keys
            .into_iter()
            .map(|(key, json)| Ok((Sha256::digest(encoded(&(options.seed, key))?), key, json)))
            .collect::<Result<_>>()?;
        ranked.sort_by_key(|left| left.0);
        ranked.truncate(options.sample_size.unwrap_or(0) as usize);
        keys = ranked
            .into_iter()
            .map(|(_, key, json)| (key, json))
            .collect();
        keys.sort_by(|left, right| left.1.cmp(&right.1));
    }
    if keys.len() > options.limits.max_units as usize {
        return Err(Failure::AnalysisBudget(format!(
            "Selection has {} units; narrow it or explicitly choose sample_size.",
            keys.len()
        )));
    }
    let mut units = Vec::new();
    let mut total_bytes = 0_usize;
    for (key, _) in keys {
        work.check()?;
        let content = contents
            .remove(&key)
            .ok_or(Failure::InvalidDataset("Missing prepared text."))?;
        total_bytes = total_bytes
            .checked_add(content.len())
            .ok_or(super::Error::Budget)?;
        if total_bytes > options.limits.max_text_bytes as usize {
            return Err(Failure::AnalysisBudget(format!(
                "Selected text exceeds {} bytes; narrow or sample.",
                options.limits.max_text_bytes
            )));
        }
        units.push(unit(
            key,
            &eligible[&key],
            content,
            selected.chats[&(key.0, key.1)],
            borrowed.remove(&key).unwrap_or_default(),
            options,
            work,
        )?);
    }
    let chat_units = units.len();
    let mut memory_units = 0_u64;
    for memory in &selected.memories {
        work.check()?;
        total_bytes = total_bytes
            .checked_add(memory.body.len())
            .ok_or(super::Error::Budget)?;
        if total_bytes > options.limits.max_text_bytes as usize {
            return Err(Failure::AnalysisBudget(format!(
                "Selected text exceeds {} bytes; narrow or sample.",
                options.limits.max_text_bytes
            )));
        }
        units.push(memory_unit(memory, options)?);
        memory_units += 1;
    }
    if units.len() > options.limits.max_units as usize {
        return Err(Failure::AnalysisBudget(format!(
            "Selection has {} units; narrow it or explicitly choose sample_size.",
            units.len()
        )));
    }
    let mut sorted_excluded: Vec<_> = excluded
        .drain(..)
        .map(|unit| Ok((encoded(&unit.reference)?, unit)))
        .collect::<Result<_>>()?;
    sorted_excluded.sort_by(|left, right| left.0.cmp(&right.0));
    let coverage = Coverage {
        selected_units: selected.selected_units,
        empty_units,
        eligible_units: eligible.len() as u64,
        sampled_out_units: (eligible.len() - chat_units) as u64,
        attempted_units: units.len() as u64,
        unusable_units: 0,
        analysed_units: 0,
        unknown_time_messages: selected.unknown_time_messages,
        selected_messages: selected.selected_messages,
        text_bytes: total_bytes as u64,
        sampled: chat_units < eligible.len(),
        subagent_excluded_units: selected.subagent_excluded_units,
        cleaned_empty_units,
        focus_excluded_units: 0,
        unclassified_units: 0,
        acknowledgement_excluded_units: sorted_excluded.len() as u64,
        memory_units,
        memory_evidence_overlap_units: selected.memory_evidence_overlap_units,
    };
    Ok(Prepared {
        source_revision: data.source_revision.clone(),
        scope: data.scope.clone(),
        excluded_undated_messages: data.excluded_undated_messages,
        excluded_automated_messages: data.excluded_automated_messages,
        sources: data.sources.clone(),
        warnings: data.warnings.clone(),
        unit: options.unit,
        text: options.text,
        coverage,
        units,
        preparation_changes: changes,
        guidance: guidance(options, work)?,
        acknowledgement_excluded: sorted_excluded.into_iter().map(|(_, unit)| unit).collect(),
    })
}
