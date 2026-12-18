//! Decode the fixed logical views used by service-owned reflection reads.
//! These are query results, never a deserializer for uploaded memory records.
use super::{MemoryLink, MemoryRead, MemoryRow, RecordEvidence};
use crate::analytics::{ResultSet, Scalar};

fn text(value: Option<&Scalar>) -> Option<String> {
    match value {
        Some(Scalar::Text(value)) => Some(value.clone()),
        _ => None,
    }
}

fn integer(value: Option<&Scalar>) -> Option<i64> {
    match value {
        Some(Scalar::Integer(value)) => Some(*value),
        Some(Scalar::Text(value)) => value.parse().ok(),
        _ => None,
    }
}

/// A row of `REFLECTION_MEMORY`, including its optional surviving evidence.
pub fn record(row: &[Scalar]) -> Option<MemoryRow> {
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

/// A row of `REFLECTION_MEMORY_LINKS`.
pub fn link(row: &[Scalar]) -> Option<MemoryLink> {
    Some(MemoryLink {
        source_id: text(row.first())?,
        record_id: text(row.get(1))?,
        target_id: text(row.get(2))?,
        linked_at: integer(row.get(3))?,
    })
}

/// A row of `REFLECTION_MEMORY_READS`, with its count and asking agents.
pub fn asked(row: &[Scalar]) -> Option<MemoryRead> {
    Some(MemoryRead {
        record: record(row)?,
        asked: integer(row.get(17))?,
        agents: text(row.get(18)).map_or_else(Vec::new, |agents| {
            agents.lines().map(str::to_owned).collect()
        }),
    })
}

/// The legacy v3 period fingerprint preserves decimal integer spelling and
/// undated coverage, so old clients and native cache reads identify one period.
pub fn fingerprint(result: &ResultSet) -> Option<String> {
    let [row] = result.rows.as_slice() else {
        return None;
    };
    let mut parts = vec![
        "3".to_owned(),
        result.provenance.excluded_undated_messages.to_string(),
    ];
    for value in row {
        parts.push(match value {
            Scalar::Integer(value) => value.to_string(),
            Scalar::Text(value)
                if !value.is_empty()
                    && value
                        .bytes()
                        .all(|byte| byte == b'-' || byte.is_ascii_digit()) =>
            {
                value.clone()
            }
            _ => return None,
        });
    }
    (parts.len() == 7).then(|| parts.join(":"))
}
