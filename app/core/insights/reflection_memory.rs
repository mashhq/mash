//! The memory a period settled. The service reads the period's records and
//! supersessions from its memory views; Mash Insights counts them into the
//! facts (`insights/src/mash/insights/reflection/memory.py`), mirrored here.
//! The rows also name the month's memory in its fingerprint, so a record
//! saved, revised, replaced, withdrawn or forgotten in a month retires that
//! month's kept facts and no other's.
use super::Period;
use crate::{analytics, config::ResolvedConfig};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// More rows than this are not counted: the facts then say nothing of memory.
const MAX_ROWS: u32 = 2_000;

/// One message a record cites, with the words it quotes.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct RecordEvidence {
    pub chat_id: String,
    pub message_id: String,
    pub quote: String,
}

/// A record at its current revision, as the service's memory views read it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct MemoryRow {
    pub source_id: String,
    pub node: String,
    pub id: String,
    pub revision: i64,
    pub kind: String,
    pub body: String,
    pub state: Option<String>,
    pub review: Option<String>,
    pub project: Option<String>,
    pub project_key: Option<String>,
    pub project_name: Option<String>,
    pub agent: Option<String>,
    /// Milliseconds since the epoch.
    pub first_saved_at: i64,
    pub ended_at: Option<i64>,
    pub evidence: Option<RecordEvidence>,
}

/// A supersession made in the period: `record_id` replaced `target_id`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct MemoryLink {
    pub source_id: String,
    pub record_id: String,
    pub target_id: String,
    pub linked_at: i64,
}

/// A record agents asked for in the period, with how often and by whom.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct MemoryRead {
    pub record: MemoryRow,
    pub asked: i64,
    /// The asking agents' names, as the usage log has them.
    pub agents: Vec<String>,
}

/// What the service read of the period's memory, sent with the reflection.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct MemoryRows {
    pub records: Vec<MemoryRow>,
    pub links: Vec<MemoryLink>,
    /// The records asked for most in the period, most first; absent when the
    /// service has no read signal to count them from.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reads: Option<Vec<MemoryRead>>,
}

/// The period's memory on the selected machines, or nothing when the service
/// cannot read it (one from before the memory views) or it holds more rows
/// than the bound: the facts then leave memory out instead of undercounting.
pub(super) async fn read(
    configuration: &ResolvedConfig,
    nodes: Option<Vec<String>>,
    period: &Period,
    selection: Option<analytics::QueryScope>,
) -> Option<MemoryRows> {
    let records = rows(
        configuration,
        nodes.clone(),
        period,
        analytics::REFLECTION_MEMORY,
        selection.clone(),
    )
    .await?;
    let links = rows(
        configuration,
        nodes.clone(),
        period,
        analytics::REFLECTION_MEMORY_LINKS,
        selection.clone(),
    )
    .await?;
    // A service from before the read signal refuses the view: the rest of
    // the period's memory is still read.
    let reads = rows(
        configuration,
        nodes,
        period,
        analytics::REFLECTION_MEMORY_READS,
        selection,
    )
    .await
    .and_then(|rows| rows.iter().map(|row| asked(row)).collect());
    Some(MemoryRows {
        records: records
            .iter()
            .map(|row| record(row))
            .collect::<Option<_>>()?,
        links: links.iter().map(|row| link(row)).collect::<Option<_>>()?,
        reads,
    })
}

/// The memory's part of a period's fingerprint: a digest of its rows, or a
/// mark that they were not read.
pub(super) fn term(memory: Option<&MemoryRows>) -> String {
    let Some(encoded) = memory.and_then(|rows| serde_json::to_vec(rows).ok()) else {
        return "-".to_owned();
    };
    blake3::hash(&encoded).to_hex()[..32].to_owned()
}

async fn rows(
    configuration: &ResolvedConfig,
    nodes: Option<Vec<String>>,
    period: &Period,
    sql: &str,
    selection: Option<analytics::QueryScope>,
) -> Option<Vec<Vec<analytics::Scalar>>> {
    let server = crate::core::required_shared(configuration).ok()?;
    let result = crate::shared::client::analytics::query(
        server,
        &analytics::Query {
            nodes,
            selection,
            sql: sql.into(),
            parameters: BTreeMap::from([
                ("from".into(), analytics::Scalar::Text(period.start.clone())),
                ("to".into(), analytics::Scalar::Text(period.end.clone())),
            ]),
            limits: analytics::Limits {
                max_rows: MAX_ROWS,
                max_bytes: 8_000_000,
                timeout_ms: 30_000,
            },
        },
    )
    .await
    .ok()?;
    (!result.truncated).then_some(result.rows)
}

fn text(value: Option<&analytics::Scalar>) -> Option<String> {
    match value {
        Some(analytics::Scalar::Text(value)) => Some(value.clone()),
        _ => None,
    }
}

fn integer(value: Option<&analytics::Scalar>) -> Option<i64> {
    match value {
        Some(analytics::Scalar::Integer(value)) => Some(*value),
        Some(analytics::Scalar::Text(value)) => value.parse().ok(),
        _ => None,
    }
}

fn record(row: &[analytics::Scalar]) -> Option<MemoryRow> {
    let evidence = match (text(row.get(12)), text(row.get(13)), text(row.get(14))) {
        (Some(chat_id), Some(message_id), Some(quote)) => Some(RecordEvidence {
            chat_id,
            message_id,
            quote,
        }),
        _ => None,
    };
    Some(MemoryRow {
        source_id: text(row.first())?,
        node: text(row.get(1))?,
        id: text(row.get(2))?,
        revision: integer(row.get(3))?,
        kind: text(row.get(4))?,
        body: text(row.get(5))?,
        state: text(row.get(6)),
        review: text(row.get(7)),
        project: text(row.get(8)),
        project_key: text(row.get(15)),
        project_name: text(row.get(16)),
        agent: text(row.get(9)),
        first_saved_at: integer(row.get(10))?,
        ended_at: integer(row.get(11)),
        evidence,
    })
}

fn link(row: &[analytics::Scalar]) -> Option<MemoryLink> {
    Some(MemoryLink {
        source_id: text(row.first())?,
        record_id: text(row.get(1))?,
        target_id: text(row.get(2))?,
        linked_at: integer(row.get(3))?,
    })
}

fn asked(row: &[analytics::Scalar]) -> Option<MemoryRead> {
    Some(MemoryRead {
        record: record(row)?,
        asked: integer(row.get(17))?,
        agents: text(row.get(18)).map_or_else(Vec::new, |agents| {
            agents.lines().map(str::to_owned).collect()
        }),
    })
}

/// Memory saved and changed in the period; every item cites its record.
#[derive(Debug, Clone, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct MemoryFacts {
    pub kind: MemoryKind,
    /// Records first saved in the period, and how many of them still stand.
    pub saved: u64,
    pub standing: u64,
    /// Those records by project, most first, each with one of them.
    pub settled: Vec<SettledProject>,
    /// Records the period replaced, newest first, of `changes` in all.
    pub changed_mind: Vec<ChangedMind>,
    pub changes: u64,
    /// Records withdrawn in the period, newest first, of `endings` in all.
    pub ended: Vec<EndedRecord>,
    pub endings: u64,
    /// The records agents asked for most in the period, most first, at most
    /// three; null when the service's usage log could not be read.
    #[serde(default)]
    pub leaned_on: Option<Vec<LeanedOn>>,
}

/// A record agents asked for in the period: how often, and which agents.
#[derive(Debug, Clone, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct LeanedOn {
    pub record: CitedRecord,
    pub asked: u64,
    pub agents: Vec<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum MemoryKind {
    ReflectionMemory,
}

#[derive(Debug, Clone, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SettledProject {
    /// Null for records saved for no project.
    pub name: Option<String>,
    pub records: u64,
    pub example: CitedRecord,
}

/// A record the period replaced, and the one that replaced it.
#[derive(Debug, Clone, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ChangedMind {
    pub was: CitedRecord,
    pub now: CitedRecord,
    pub changed_at: String,
}

/// A record withdrawn in the period with nothing in its place.
#[derive(Debug, Clone, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct EndedRecord {
    pub record: CitedRecord,
    pub ended_at: String,
}

/// A record shown as a fact: its statement, and what it cites.
#[derive(Debug, Clone, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct CitedRecord {
    pub source_id: String,
    /// The machine that saved it.
    pub node: String,
    pub record_id: String,
    /// `decision`, `preference` or `note`.
    pub kind: String,
    pub statement: String,
    pub truncated: bool,
    pub project: Option<String>,
    pub agent: Option<String>,
    pub saved_at: String,
    /// Null when the record's evidence no longer holds.
    pub evidence: Option<CitedMessage>,
    /// The topic icon the dashboard draws it with: the nearest of the list to
    /// its statement. The Insights runtime sends none.
    #[serde(default, skip_serializing_if = "crate::records::TopicIcon::unset")]
    pub icon: Option<crate::records::TopicIcon>,
}

/// A message a record rests on: where to open it, and its quoted words.
#[derive(Debug, Clone, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct CitedMessage {
    pub source_id: String,
    pub chat_id: String,
    pub message_id: String,
    pub quote: String,
}

#[cfg(test)]
mod tests {
    use super::*;
    use analytics::Scalar::{Integer, Null, Text};

    fn row() -> Vec<analytics::Scalar> {
        let mut row: Vec<_> = ["source", "laptop", "record"]
            .into_iter()
            .map(|value| Text(value.into()))
            .collect();
        row.push(Integer(2));
        row.extend(["decision", "Deploy from main", "accepted"].map(|value| Text(value.into())));
        row.extend([Null, Text("github.com/acme/atlas".into()), Null]);
        row.extend([Integer(1_800_000_000_000), Null]);
        row.extend(["chat", "message", "from main"].map(|value| Text(value.into())));
        row.extend([Text("github.com/acme/atlas".into()), Text("Atlas".into())]);
        row
    }

    #[test]
    fn reflection_memory_rows_are_read_from_the_service_columns() {
        let read = record(&row()).unwrap();
        assert_eq!((read.id.as_str(), read.revision), ("record", 2));
        assert_eq!(read.review, None);
        assert_eq!(read.project.as_deref(), Some("github.com/acme/atlas"));
        assert_eq!(read.evidence.as_ref().unwrap().quote, "from main");
        // A record whose evidence no longer holds cites no message.
        let mut uncited = row();
        uncited[13] = Null;
        assert_eq!(record(&uncited).unwrap().evidence, None);
        // A row without its identity or time is not a record.
        for missing in [2, 3, 10] {
            let mut broken = row();
            broken[missing] = Null;
            assert_eq!(record(&broken), None, "{missing}");
        }
        let linked = [
            Text("source".into()),
            Text("new".into()),
            Text("old".into()),
            Integer(5),
        ];
        assert_eq!(link(&linked).unwrap().target_id, "old");
        assert_eq!(link(&linked[..3]), None);
        // An asked record is a record's row, then its count and its agents.
        let mut read = row();
        read.extend([Integer(14), Text("claude-code\ncodex".into())]);
        let leaned = asked(&read).unwrap();
        assert_eq!((leaned.record.id.as_str(), leaned.asked), ("record", 14));
        assert_eq!(leaned.agents, ["claude-code", "codex"]);
        // A read that names no agent still counts.
        read[18] = Null;
        assert_eq!(asked(&read).unwrap().agents, Vec::<String>::new());
        assert_eq!(asked(&row()), None);
    }

    #[test]
    fn reflection_memory_term_changes_with_the_rows_and_marks_unread_memory() {
        let rows = |revision| MemoryRows {
            records: vec![MemoryRow {
                revision,
                ..record(&row()).unwrap()
            }],
            links: Vec::new(),
            reads: None,
        };
        assert_eq!(term(None), "-");
        assert_eq!(term(Some(&rows(2))), term(Some(&rows(2))));
        assert_ne!(term(Some(&rows(2))), term(Some(&rows(3))));
        let empty = MemoryRows {
            records: Vec::new(),
            links: Vec::new(),
            reads: None,
        };
        // What agents asked for is part of what the facts read.
        let asked = MemoryRows {
            reads: Some(Vec::new()),
            ..empty.clone()
        };
        assert_ne!(term(Some(&asked)), term(Some(&empty)));
        assert_ne!(term(Some(&empty)), "-");
        assert_eq!(term(Some(&empty)).len(), 32);
    }

    #[test]
    fn reflection_memory_facts_follow_the_runtime_contract() {
        let cited = serde_json::json!({
            "source_id": "source", "node": "laptop", "record_id": "record",
            "kind": "decision", "statement": "Deploy from main", "truncated": false,
            "project": "atlas", "agent": null, "saved_at": "2026-11-18T09:00:00-05:00",
            "evidence": {"source_id": "source", "chat_id": "chat", "message_id": "message",
                         "quote": "from main"},
        });
        let facts: MemoryFacts = serde_json::from_value(serde_json::json!({
            "kind": "reflection_memory", "saved": 1, "standing": 1,
            "settled": [{"name": null, "records": 1, "example": cited}],
            "changed_mind": [{"was": cited, "now": cited,
                              "changed_at": "2026-11-18T09:00:00-05:00"}],
            "changes": 1,
            "ended": [{"record": cited, "ended_at": "2026-11-25T09:00:00-05:00"}],
            "endings": 1,
            "leaned_on": [{"record": cited, "asked": 14, "agents": ["claude-code"]}],
        }))
        .unwrap();
        assert_eq!(facts.leaned_on.as_ref().unwrap()[0].asked, 14);
        assert_eq!(facts.settled[0].example.record_id, "record");
        assert_eq!(
            facts.changed_mind[0].was.evidence.as_ref().unwrap().quote,
            "from main"
        );
    }
}
