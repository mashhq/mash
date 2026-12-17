use super::*;
use crate::analytics::Column;

mod scope;

fn result(text: &str, count: u32) -> ResultSet {
    let columns = [
        "source_id",
        "chat_id",
        "id",
        "ordinal",
        "role",
        "dialogue_text",
        "node",
        "created_at",
    ]
    .map(|name| Column {
        name: name.into(),
        kind: "text".into(),
    })
    .to_vec();
    let rows = (0..count)
        .map(|ordinal| {
            vec![
                Scalar::Text("source-a".into()),
                Scalar::Text("chat-a".into()),
                Scalar::Text(format!("message-{ordinal}")),
                Scalar::Integer(i64::from(ordinal)),
                Scalar::Text("user".into()),
                Scalar::Text(text.into()),
                Scalar::Text("machine-a".into()),
                Scalar::Text("2026-12-01T10:00:00Z".into()),
            ]
        })
        .collect();
    ResultSet {
        columns,
        rows,
        truncated: false,
        provenance: Provenance {
            source_revision: "42".into(),
            sources: vec![],
            sql: SQL.into(),
            parameters: BTreeMap::new(),
            executed_at: "2026-12-17T10:00:00Z".into(),
            scope: Some(QueryScope::default()),
            excluded_undated_messages: 0,
            coverage: vec![],
        },
        warnings: vec![],
    }
}

#[test]
fn reading_sql_is_accepted_by_the_service() {
    crate::analytics::sql::check(SQL, &["after".into()]).unwrap();
}

#[test]
fn pages_keep_message_identity_and_continue_only_when_more_exists() {
    let page = page(
        result("Made-up dialogue", 3),
        2,
        crate::redaction::Policy::ON,
    )
    .unwrap();
    assert_eq!(page.messages.len(), 2);
    assert_eq!(page.messages[1].message_id, "message-1");
    assert_eq!(page.next_after, Some(1));
    assert!(page.truncated);
    assert_eq!(page.provenance.source_revision, "42");
    let page = super::page(result("Last message", 1), 2, crate::redaction::Policy::ON).unwrap();
    assert_eq!(page.next_after, None);
    assert!(!page.truncated);
}

#[test]
fn clipped_messages_are_explicit_even_when_there_is_no_next_page() {
    let page = page(
        result(&"界".repeat(MAX_TEXT + 1), 1),
        2,
        crate::redaction::Policy::ON,
    )
    .unwrap();
    assert_eq!(page.messages[0].text.chars().count(), MAX_TEXT);
    assert!(page.messages[0].text_truncated);
    assert!(page.truncated);
    assert_eq!(page.next_after, None);
}

#[test]
fn malformed_rows_fail_instead_of_fabricating_citations() {
    let mut broken = result("Made-up dialogue", 1);
    broken.rows[0][2] = Scalar::Null;
    assert!(page(broken, 2, crate::redaction::Policy::ON).is_err());
    let mut tool = result("Tool output", 1);
    tool.rows[0][4] = Scalar::Text("tool".into());
    assert!(page(tool, 2, crate::redaction::Policy::ON).is_err());
}

#[test]
fn read_limits_reject_unbounded_requests() {
    for limit in [0, 33, u32::MAX] {
        assert!(
            Read {
                chat: ChatRef {
                    source_id: "source-a".into(),
                    chat_id: "chat-a".into()
                },
                after: None,
                limit
            }
            .validate()
            .is_err()
        );
    }
}
