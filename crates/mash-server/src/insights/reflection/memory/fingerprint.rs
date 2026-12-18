//! Stable sorted memory revision identity; usage reads never enter the digest.
use super::{Error, Result, Work, bounds};
use crate::insights::analysis::topics;
use mash_protocol::insights::reflection::memory::{
    MemoryLink, MemoryRow, MemoryRows, RecordEvidence,
};
use serde::Serialize;
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeSet,
    fmt::Write as _,
    io::{self, Write},
};

// Field order is the original OPT_SORT_KEYS projection, including nulls. The
// service's shared MemoryRow serializer keeps its own public schema unchanged.
#[derive(Serialize)]
struct Row<'a> {
    agent: &'a Option<String>,
    body: &'a str,
    ended_at: Option<i64>,
    evidence: Option<Evidence<'a>>,
    first_saved_at: i64,
    id: &'a str,
    kind: &'a str,
    node: &'a str,
    project: &'a Option<String>,
    project_key: &'a Option<String>,
    project_name: &'a Option<String>,
    review: &'a Option<String>,
    revision: i64,
    source_id: &'a str,
    state: &'a Option<String>,
}
#[derive(Serialize)]
struct Evidence<'a> {
    chat_id: &'a str,
    message_id: &'a str,
    quote: &'a str,
}
impl<'a> From<&'a RecordEvidence> for Evidence<'a> {
    fn from(value: &'a RecordEvidence) -> Self {
        Self {
            chat_id: &value.chat_id,
            message_id: &value.message_id,
            quote: &value.quote,
        }
    }
}
impl<'a> From<&'a MemoryRow> for Row<'a> {
    fn from(value: &'a MemoryRow) -> Self {
        Self {
            agent: &value.agent,
            body: &value.body,
            ended_at: value.ended_at,
            evidence: value.evidence.as_ref().map(Evidence::from),
            first_saved_at: value.first_saved_at,
            id: &value.id,
            kind: &value.kind,
            node: &value.node,
            project: &value.project,
            project_key: &value.project_key,
            project_name: &value.project_name,
            review: &value.review,
            revision: value.revision,
            source_id: &value.source_id,
            state: &value.state,
        }
    }
}
#[derive(Serialize)]
struct Link<'a> {
    linked_at: i64,
    record_id: &'a str,
    source_id: &'a str,
    target_id: &'a str,
}
impl<'a> From<&'a MemoryLink> for Link<'a> {
    fn from(value: &'a MemoryLink) -> Self {
        Self {
            linked_at: value.linked_at,
            record_id: &value.record_id,
            source_id: &value.source_id,
            target_id: &value.target_id,
        }
    }
}

struct Hasher<'a, 'b> {
    digest: Sha256,
    bytes: usize,
    work: &'a Work<'b>,
}
impl Write for Hasher<'_, '_> {
    fn write(&mut self, value: &[u8]) -> io::Result<usize> {
        self.bytes = self
            .bytes
            .checked_add(value.len())
            .ok_or_else(|| io::Error::other("memory digest overflow"))?;
        self.work
            .allocation(self.bytes)
            .map_err(|_| io::Error::other("memory digest stopped"))?;
        self.digest.update(value);
        Ok(value.len())
    }
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

pub(in super::super) fn fingerprint(rows: &MemoryRows, work: &Work<'_>) -> Result<String> {
    bounds::admit(rows, work)?;
    let mut records = Vec::new();
    records
        .try_reserve_exact(rows.records.len())
        .map_err(|_| topics::Error::Budget)?;
    records.extend(&rows.records);
    records.sort_by_key(|row| (row.source_id.as_str(), row.id.as_str()));
    let mut links = Vec::new();
    links
        .try_reserve_exact(rows.links.len())
        .map_err(|_| topics::Error::Budget)?;
    links.extend(&rows.links);
    links.sort_by_key(|link| {
        (
            link.source_id.as_str(),
            link.record_id.as_str(),
            link.target_id.as_str(),
        )
    });
    work.check()?;
    let mut canonical_records = Vec::new();
    canonical_records
        .try_reserve_exact(records.len())
        .map_err(|_| topics::Error::Budget)?;
    for row in records {
        work.check()?;
        canonical_records.push(Row::from(row));
    }
    let mut canonical_links = Vec::new();
    canonical_links
        .try_reserve_exact(links.len())
        .map_err(|_| topics::Error::Budget)?;
    for link in links {
        work.check()?;
        canonical_links.push(Link::from(link));
    }
    let mut output = Hasher {
        digest: Sha256::new(),
        bytes: 0,
        work,
    };
    if serde_json::to_writer(&mut output, &(canonical_records, canonical_links)).is_err() {
        work.check()?;
        return Err(topics::Error::Budget.into());
    }
    let mut encoded = String::new();
    encoded
        .try_reserve_exact(64)
        .map_err(|_| topics::Error::Budget)?;
    for byte in output.digest.finalize() {
        write!(encoded, "{byte:02x}")
            .map_err(|_| Error::InvalidDataset("memory digest encoding failed"))?;
    }
    Ok(encoded)
}

pub(in super::super) fn names<'a>(
    rows: &'a MemoryRows,
    work: &Work<'_>,
) -> Result<BTreeSet<(&'a str, &'a str)>> {
    bounds::admit(rows, work)?;
    let mut result = BTreeSet::new();
    for row in &rows.records {
        work.check()?;
        result.insert((row.source_id.as_str(), row.id.as_str()));
    }
    Ok(result)
}
