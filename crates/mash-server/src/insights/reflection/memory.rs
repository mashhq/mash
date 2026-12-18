//! Deterministic memory facts from already authorized, masked service rows.
//! Missing coverage stays unknown; this module performs no reads or inference.
mod bounds;
mod cite;
mod fingerprint;
mod settled;
#[cfg(test)]
pub(super) mod tests;

use super::{Error, Result, Work, period::Resolved};
pub(super) use bounds::{input_bytes, retained_bytes};
pub(super) use fingerprint::{fingerprint, names};
use mash_protocol::insights::reflection::memory::{
    ChangedMind, EndedRecord, LeanedOn, MemoryFacts, MemoryKind, MemoryRow, MemoryRows,
};
use std::collections::{BTreeMap, BTreeSet};

pub(super) fn stands(row: &MemoryRow) -> bool {
    !matches!(row.state.as_deref(), Some("superseded" | "withdrawn"))
}

fn rank(row: &MemoryRow) -> (bool, bool) {
    (!stands(row), row.evidence.is_none())
}

/// A path/address basename; the caller owns project alias and scope resolution.
pub(super) fn project_name(value: Option<&str>) -> Option<&str> {
    let value = value?.trim_end_matches(['/', '\\']);
    let name = value.rsplit(['/', '\\']).next()?;
    let name = name.strip_suffix(".git").unwrap_or(name);
    (!name.is_empty()).then_some(name)
}

fn project_key(row: &MemoryRow) -> Option<&str> {
    row.project_key
        .as_deref()
        .filter(|value| !value.is_empty())
        .or(row.project.as_deref())
}

fn label(row: &MemoryRow) -> Option<&str> {
    row.project_name
        .as_deref()
        .filter(|value| !value.is_empty())
        .or_else(|| project_name(row.project.as_deref()))
}

pub(super) fn facts(
    rows: Option<&MemoryRows>,
    period: &Resolved,
    work: &Work<'_>,
) -> Result<Option<MemoryFacts>> {
    work.check()?;
    let Some(rows) = rows else {
        return Ok(None);
    };
    bounds::admit(rows, work)?;
    let (start, end) = period.bounds_ms;
    // Both dictionaries keep the last row for duplicate keys, as the original
    // service-row projection does. Counting below never deduplicates records.
    let mut by_name = BTreeMap::new();
    for row in &rows.records {
        work.check()?;
        by_name.insert((row.source_id.as_str(), row.id.as_str()), row);
    }
    let mut links = Vec::new();
    for link in &rows.links {
        work.check()?;
        if start <= link.linked_at
            && link.linked_at < end
            && by_name.contains_key(&(link.source_id.as_str(), link.record_id.as_str()))
            && by_name.contains_key(&(link.source_id.as_str(), link.target_id.as_str()))
        {
            links.push(link);
        }
    }
    links.sort_by_key(|link| {
        (
            std::cmp::Reverse(link.linked_at),
            link.source_id.as_str(),
            link.record_id.as_str(),
        )
    });
    let mut changed_mind = Vec::new();
    for link in links.iter().take(5) {
        work.check()?;
        changed_mind.push(ChangedMind {
            was: cite::record(
                by_name[&(link.source_id.as_str(), link.target_id.as_str())],
                period,
                work,
            )?,
            now: cite::record(
                by_name[&(link.source_id.as_str(), link.record_id.as_str())],
                period,
                work,
            )?,
            changed_at: cite::local(link.linked_at, period)?,
        });
    }
    let mut ended = Vec::new();
    for row in &rows.records {
        work.check()?;
        if row.state.as_deref() == Some("withdrawn")
            && row.ended_at.is_some_and(|at| start <= at && at < end)
        {
            ended.push(row);
        }
    }
    ended.sort_by_key(|row| {
        (
            std::cmp::Reverse(row.ended_at.unwrap_or(0)),
            row.source_id.as_str(),
            row.id.as_str(),
        )
    });
    let mut ended_facts = Vec::new();
    for row in ended.iter().take(5) {
        work.check()?;
        ended_facts.push(EndedRecord {
            record: cite::record(row, period, work)?,
            ended_at: cite::local(row.ended_at.unwrap_or(0), period)?,
        });
    }
    let settled::Saved {
        count,
        standing,
        projects,
    } = settled::facts(rows, period, work)?;
    Ok(Some(MemoryFacts {
        kind: MemoryKind::ReflectionMemory,
        saved: count,
        standing,
        settled: projects,
        changed_mind,
        changes: links.len() as u64,
        ended: ended_facts,
        endings: ended.len() as u64,
        leaned_on: leaned_on(rows, period, work)?,
    }))
}

fn leaned_on(
    rows: &MemoryRows,
    period: &Resolved,
    work: &Work<'_>,
) -> Result<Option<Vec<LeanedOn>>> {
    let Some(reads) = &rows.reads else {
        return Ok(None);
    };
    let mut ordered: Vec<_> = reads.iter().collect();
    ordered.sort_by_key(|read| {
        (
            std::cmp::Reverse(read.asked),
            read.record.source_id.as_str(),
            read.record.id.as_str(),
        )
    });
    let mut facts = Vec::new();
    for read in ordered.into_iter().take(3) {
        work.check()?;
        let agents: BTreeSet<_> = read.agents.iter().cloned().collect();
        facts.push(LeanedOn {
            record: cite::record(&read.record, period, work)?,
            asked: u64::try_from(read.asked)
                .map_err(|_| Error::InvalidDataset("invalid memory read count"))?,
            agents: agents.into_iter().collect(),
        });
    }
    Ok(Some(facts))
}
