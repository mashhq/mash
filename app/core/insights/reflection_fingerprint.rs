//! A period's history fingerprint, computed by the service in milliseconds, by
//! which Mash Insights serves a period's kept facts instead of reading the
//! period's dialogue again (`insights/.../reflection/service.py`, `cached`).
use crate::{analytics, config::ResolvedConfig};
use std::collections::BTreeMap;

/// Changes with the fingerprint's own SQL or how its row is written.
const VERSION: u32 = 3;

/// The fingerprint of the period's history on the selected machines, or
/// nothing when the service cannot compute one, as a service from before
/// fingerprints cannot: the period is then read without its kept facts.
///
/// It covers what the facts are measured from: every dialogue message of the
/// period with its identity, place, time, origin and content fingerprint; the
/// chats with history in the period; which machine each source is; and the
/// count of undated messages. Forgetting a chat removes its rows, so the
/// fingerprint changes. A machine's coverage is left out: it reads partial
/// while that machine publishes, and the facts do not depend on it. Which
/// code measures the facts is the runtime's to check.
pub(super) async fn fingerprint(
    configuration: &ResolvedConfig,
    nodes: Option<Vec<String>>,
    start: i64,
    end: i64,
    scope: Option<analytics::QueryScope>,
) -> Option<String> {
    let server = crate::core::required_shared(configuration).ok()?;
    let result = crate::shared::client::analytics::query(
        server,
        &analytics::Query {
            nodes,
            selection: Some(scope.unwrap_or_else(|| analytics::QueryScope {
                start: Some(start),
                end: Some(end),
                ..analytics::QueryScope::default()
            })),
            sql: analytics::REFLECTION_FINGERPRINT.into(),
            parameters: BTreeMap::new(),
            limits: analytics::Limits {
                max_rows: 1,
                max_bytes: 64 * 1024,
                timeout_ms: 10_000,
            },
        },
    )
    .await
    .ok()?;
    written(&result)
}

fn written(result: &analytics::ResultSet) -> Option<String> {
    let [row] = result.rows.as_slice() else {
        return None;
    };
    let mut parts = vec![
        VERSION.to_string(),
        result.provenance.excluded_undated_messages.to_string(),
    ];
    for value in row {
        parts.push(match value {
            analytics::Scalar::Integer(value) => value.to_string(),
            analytics::Scalar::Text(value)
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

#[cfg(test)]
mod tests {
    use super::*;

    fn result(row: Vec<analytics::Scalar>, undated: u64) -> analytics::ResultSet {
        analytics::ResultSet {
            columns: Vec::new(),
            rows: vec![row],
            truncated: false,
            provenance: analytics::Provenance {
                source_revision: "revision".into(),
                sources: Vec::new(),
                sql: String::new(),
                parameters: BTreeMap::new(),
                executed_at: String::new(),
                scope: None,
                excluded_undated_messages: undated,
                coverage: Vec::new(),
            },
            warnings: Vec::new(),
        }
    }

    #[test]
    fn reflection_fingerprint_is_written_from_its_one_row() {
        use analytics::Scalar::{Integer, Null, Text};
        let row = || {
            vec![
                Integer(3),
                Text("-12".into()),
                Integer(1),
                Text("7".into()),
                Text("0".into()),
            ]
        };
        assert_eq!(
            written(&result(row(), 2)).as_deref(),
            Some("3:2:3:-12:1:7:0")
        );
        assert_ne!(written(&result(row(), 2)), written(&result(row(), 3)));
        let mut short = row();
        short.pop();
        assert_eq!(written(&result(short, 0)), None);
        let mut odd = row();
        odd[1] = Text("1e3".into());
        assert_eq!(written(&result(odd, 0)), None);
        let mut missing = row();
        missing[3] = Null;
        assert_eq!(written(&result(missing, 0)), None);
    }
}
