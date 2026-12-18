//! Project counts, disambiguated labels and the earliest best-ranked evidence.
use super::{Resolved, Result, Work, cite, label, project_key, rank, stands};
use mash_protocol::insights::reflection::memory::{MemoryRow, MemoryRows, SettledProject};
use std::collections::BTreeMap;

pub(super) struct Saved {
    pub count: u64,
    pub standing: u64,
    pub projects: Vec<SettledProject>,
}

pub(super) fn facts(rows: &MemoryRows, period: &Resolved, work: &Work<'_>) -> Result<Saved> {
    let (start, end) = period.bounds_ms;
    let mut labels = BTreeMap::new();
    let mut saved = Vec::new();
    for row in &rows.records {
        work.check()?;
        labels.insert(project_key(row), label(row));
        if start <= row.first_saved_at && row.first_saved_at < end {
            saved.push(row);
        }
    }
    let mut label_counts = BTreeMap::<Option<&str>, usize>::new();
    for label in labels.values() {
        work.check()?;
        *label_counts.entry(*label).or_default() += 1;
    }
    saved.sort_by_key(|row| (row.first_saved_at, row.source_id.as_str(), row.id.as_str()));
    work.check()?;
    let mut counts = BTreeMap::<Option<&str>, (usize, &MemoryRow)>::new();
    let mut standing = 0;
    for row in &saved {
        work.check()?;
        standing += u64::from(stands(row));
        let entry = counts.entry(project_key(row)).or_insert((0, row));
        entry.0 += 1;
        if rank(row) < rank(entry.1) {
            entry.1 = row;
        }
    }
    let mut projects: Vec<_> = counts.into_iter().collect();
    projects.sort_by_key(|(key, (count, _))| {
        (std::cmp::Reverse(*count), key.is_none(), key.unwrap_or(""))
    });
    let mut settled = Vec::new();
    for (key, (count, row)) in projects.into_iter().take(8) {
        work.check()?;
        let name = labels[&key].map(|name| {
            if label_counts[&Some(name)] > 1 {
                format!("{name} ({})", key.unwrap_or("None"))
            } else {
                name.to_owned()
            }
        });
        settled.push(SettledProject {
            name,
            records: count as u64,
            example: cite::record(row, period, work)?,
        });
    }
    Ok(Saved {
        count: saved.len() as u64,
        standing,
        projects: settled,
    })
}
