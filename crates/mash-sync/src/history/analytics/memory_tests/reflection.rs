//! The memory a period's reflection reads: what is saved, replaced or
//! withdrawn inside the period, and nothing saved outside it.
use super::{apply, cite, expected, note, store, text};
use crate::{
    history::{
        HistoryStore,
        analytics::{
            Query, REFLECTION_MEMORY, REFLECTION_MEMORY_LINKS, REFLECTION_MEMORY_READS, Scalar,
            sql, tests::query,
        },
    },
    records::{self, Change, EvidenceUse, NoteState, Scope},
    shared::server::Identity,
};

/// Around now, when the test's records are saved, and a month long past.
const NOW: (&str, &str) = ("2020-01-01T00:00:00Z", "2100-01-01T00:00:00Z");
const PAST: (&str, &str) = ("2019-11-01T00:00:00Z", "2019-12-01T00:00:00Z");

fn over(sql: &str, period: (&str, &str)) -> Query {
    let mut request = query(sql);
    request.limits.max_rows = 10_000;
    request.parameters = [("from", period.0), ("to", period.1)]
        .into_iter()
        .map(|(name, value)| (name.to_owned(), Scalar::Text(value.to_owned())))
        .collect();
    request
}

async fn count(
    store: &HistoryStore,
    identity: &Identity,
    sql: &str,
    period: (&str, &str),
) -> usize {
    rows(store, identity, sql, period).await.len()
}

async fn rows(
    store: &HistoryStore,
    identity: &Identity,
    sql: &str,
    period: (&str, &str),
) -> Vec<Vec<Scalar>> {
    let nodes = [identity.node_id.clone()];
    store
        .analyze(identity, &nodes, &over(sql, period))
        .await
        .unwrap()
        .rows
}

#[test]
fn reflection_memory_queries_are_ordinary_checked_queries() {
    let names = ["from".to_owned(), "to".to_owned()];
    for sql in [
        REFLECTION_MEMORY,
        REFLECTION_MEMORY_LINKS,
        REFLECTION_MEMORY_READS,
    ] {
        let checked = sql::check(sql, &names).unwrap();
        assert!(!checked.uses_tool_calls);
    }
}

#[tokio::test]
#[ignore = "requires disposable PostgreSQL owner and restricted analytics reader URLs"]
async fn postgres_reflection_memory_reads_what_the_period_saved_replaced_and_withdrew() {
    let (store, identity) = store().await;
    let create = |statement: &str, message: &str| Change::Create {
        scope: Scope::Personal,
        body: note(statement, NoteState::Active),
        evidence: vec![cite(message, EvidenceUse::Endorsement)],
        on_duplicate: records::DuplicatePolicy::Report,
    };
    assert_eq!(count(&store, &identity, REFLECTION_MEMORY, NOW).await, 0);
    let first = apply(
        &store,
        &identity,
        "first",
        create("Deploy from release", "message-0"),
    )
    .await;
    let kept = apply(&store, &identity, "kept", create("Use tabs", "message-1")).await;

    let saved = rows(&store, &identity, REFLECTION_MEMORY, NOW).await;
    assert_eq!(saved.len(), 2);
    let row = |rows: &[Vec<Scalar>], id: &str| {
        rows.iter().find(|row| row[2] == text(id)).unwrap().clone()
    };
    let one = row(&saved, &first.record_id);
    assert_eq!(one[1], text("analytics"));
    assert_eq!(one[3], Scalar::Integer(1));
    assert_eq!(
        one[4..7],
        ["note", "Deploy from release", "active"].map(text)
    );
    assert!(matches!(one[10], Scalar::Integer(at) if at > 1_500_000_000_000));
    assert_eq!(one[11], Scalar::Null);
    // The message it cites, in the chat it was saved from.
    assert_eq!(one[12..], ["chat", "message-0", "Question 0"].map(text));
    // A period the records were not saved in reads none of them.
    assert_eq!(count(&store, &identity, REFLECTION_MEMORY, PAST).await, 0);
    assert_eq!(
        count(&store, &identity, REFLECTION_MEMORY_LINKS, NOW).await,
        0
    );

    // A supersession: both records are read, and the link names them.
    let supersede = Change::Supersede {
        expected: expected(&first),
        body: note("Deploy from main", NoteState::Active),
        evidence: vec![cite("message-2", EvidenceUse::Endorsement)],
    };
    let second = apply(&store, &identity, "second", supersede).await;
    let replaced = rows(&store, &identity, REFLECTION_MEMORY, NOW).await;
    assert_eq!(replaced.len(), 3);
    assert_eq!(row(&replaced, &first.record_id)[6], text("superseded"));
    assert_ne!(replaced, saved);
    let links = rows(&store, &identity, REFLECTION_MEMORY_LINKS, NOW).await;
    assert_eq!(links.len(), 1);
    assert_eq!(
        links[0][1..3],
        [text(&second.record_id), text(&first.record_id)]
    );
    assert_eq!(
        count(&store, &identity, REFLECTION_MEMORY_LINKS, PAST).await,
        0
    );

    // A revision changes the row; a withdrawal dates its end.
    let withdraw = Change::Revise {
        expected: expected(&kept),
        body: note("Use tabs", NoteState::Withdrawn),
        evidence: vec![cite("message-1", EvidenceUse::Endorsement)],
    };
    apply(&store, &identity, "withdraw", withdraw).await;
    let withdrawn = row(
        &rows(&store, &identity, REFLECTION_MEMORY, NOW).await,
        &kept.record_id,
    );
    assert_eq!(withdrawn[3], Scalar::Integer(2));
    assert_eq!(withdrawn[6], text("withdrawn"));
    assert!(matches!(withdrawn[11], Scalar::Integer(_)));

    // Forgetting a record takes it out of the period.
    let forget = Change::Forget {
        expected: records::Expected {
            id: kept.record_id.clone(),
            revision: 2,
        },
    };
    apply(&store, &identity, "forget", forget).await;
    let left = rows(&store, &identity, REFLECTION_MEMORY, NOW).await;
    assert_eq!(left.len(), 2);
    assert!(left.iter().all(|row| row[2] != text(&kept.record_id)));
    store.retire(&identity).await.unwrap();
}
