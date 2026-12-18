//! Test-only decoding: the real service-owned `MemoryRows` intentionally serialize only.
use mash_protocol::insights::reflection::memory::{
    MemoryLink, MemoryRead, MemoryRow, MemoryRows, RecordEvidence,
};
use serde::Deserialize;

#[derive(Deserialize)]
pub(in super::super::super) struct Rows {
    records: Vec<Row>,
    links: Vec<Link>,
    reads: Option<Vec<Read>>,
}
#[derive(Deserialize)]
struct Row {
    source_id: String,
    node: String,
    id: String,
    revision: i64,
    kind: String,
    body: String,
    state: Option<String>,
    review: Option<String>,
    project: Option<String>,
    project_key: Option<String>,
    project_name: Option<String>,
    agent: Option<String>,
    first_saved_at: i64,
    ended_at: Option<i64>,
    evidence: Option<Evidence>,
}
#[derive(Deserialize)]
struct Evidence {
    chat_id: String,
    message_id: String,
    quote: String,
}
#[derive(Deserialize)]
struct Link {
    source_id: String,
    record_id: String,
    target_id: String,
    linked_at: i64,
}
#[derive(Deserialize)]
struct Read {
    record: Row,
    asked: i64,
    agents: Vec<String>,
}

impl From<Rows> for MemoryRows {
    fn from(value: Rows) -> Self {
        Self {
            records: value.records.into_iter().map(MemoryRow::from).collect(),
            links: value
                .links
                .into_iter()
                .map(|link| MemoryLink {
                    source_id: link.source_id,
                    record_id: link.record_id,
                    target_id: link.target_id,
                    linked_at: link.linked_at,
                })
                .collect(),
            reads: value.reads.map(|reads| {
                reads
                    .into_iter()
                    .map(|read| MemoryRead {
                        record: read.record.into(),
                        asked: read.asked,
                        agents: read.agents,
                    })
                    .collect()
            }),
        }
    }
}
impl From<Row> for MemoryRow {
    fn from(value: Row) -> Self {
        Self {
            source_id: value.source_id,
            node: value.node,
            id: value.id,
            revision: value.revision,
            kind: value.kind,
            body: value.body,
            state: value.state,
            review: value.review,
            project: value.project,
            project_key: value.project_key,
            project_name: value.project_name,
            agent: value.agent,
            first_saved_at: value.first_saved_at,
            ended_at: value.ended_at,
            evidence: value.evidence.map(|evidence| RecordEvidence {
                chat_id: evidence.chat_id,
                message_id: evidence.message_id,
                quote: evidence.quote,
            }),
        }
    }
}
