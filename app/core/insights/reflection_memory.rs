//! The memory a period settled. The service reads the period's records and
//! supersessions from its memory views; Mash Insights counts them into the
//! facts (`insights/src/mash/insights/reflection/memory.py`), mirrored here.
//! The rows also name the month's memory in its fingerprint, so a record
//! saved, revised, replaced, withdrawn or forgotten in a month retires that
//! month's kept facts and no other's.
use super::Period;
use crate::{analytics, config::ResolvedConfig};
pub use mash_protocol::insights::reflection::memory::*;
use std::collections::BTreeMap;

/// More rows than this are not counted: the facts then say nothing of memory.
const MAX_ROWS: u32 = 2_000;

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
