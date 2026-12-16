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
    assert_eq!(one[12..15], ["chat", "message-0", "Question 0"].map(text));
    assert_eq!(one[15..], [Scalar::Null, Scalar::Null]);
    // A period the records were not saved in reads none of them.
    assert_eq!(count(&store, &identity, REFLECTION_MEMORY, PAST).await, 0);
    assert_eq!(
        count(&store, &identity, REFLECTION_MEMORY_LINKS, NOW).await,
        0
    );

    // A supersession: both records are read, and the link names them.
    let supersede = Change::Supersede {
        scope: None,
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
        scope: None,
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

#[tokio::test]
#[ignore = "requires disposable PostgreSQL owner and restricted analytics reader URLs"]
async fn postgres_reflection_memory_reads_records_as_the_person_reviewed_them() {
    use records::review::{Action, Request, Target, Via};
    let (store, identity) = store().await;
    let preference = |statement: &str, review| records::Body {
        review,
        details: records::Details::Preference {
            state: records::PreferenceState::Active,
            conditions: Vec::new(),
        },
        ..note(statement, NoteState::Active)
    };
    let create = |statement: &str, review, message: &str| Change::Create {
        scope: Scope::Personal,
        body: preference(statement, review),
        evidence: vec![cite(message, EvidenceUse::Endorsement)],
        on_duplicate: records::DuplicatePolicy::Report,
    };
    let unsure = create("Retry three times", records::Review::Candidate, "message-0");
    let unsure = apply(&store, &identity, "unsure", unsure).await;
    let settled = create("Answer briefly", records::Review::Established, "message-1");
    let settled = apply(&store, &identity, "settled", settled).await;
    let review = |receipt: &records::Receipt, action, operation: &str| Request {
        operation_id: operation.into(),
        record: Target {
            node_id: None,
            id: receipt.record_id.clone(),
            revision: receipt.revision,
        },
        action,
        related: None,
        via: Via::Dashboard,
        evidence: Vec::new(),
    };
    let row = |rows: &[Vec<Scalar>], id: &str| {
        rows.iter().find(|row| row[2] == text(id)).unwrap().clone()
    };
    let saved = rows(&store, &identity, REFLECTION_MEMORY, NOW).await;
    assert_eq!(row(&saved, &unsure.record_id)[7], text("candidate"));
    assert_eq!(row(&saved, &settled.record_id)[11], Scalar::Null);

    // Kept by review: the row reads established, so the month's memory
    // fingerprint moves and a month written before the review is stale.
    let keep = review(&unsure, Action::Keep, "keep");
    store.review_record(&identity, &keep).await.unwrap();
    let kept = rows(&store, &identity, REFLECTION_MEMORY, NOW).await;
    assert_eq!(row(&kept, &unsure.record_id)[7], text("established"));
    assert_ne!(kept, saved);

    // Withdrawn by review: withdrawn from the review's time, at the owner's
    // revision, and counted in the period the review was made in.
    let withdraw = review(&settled, Action::Withdraw, "withdraw");
    store.review_record(&identity, &withdraw).await.unwrap();
    let ended = row(
        &rows(&store, &identity, REFLECTION_MEMORY, NOW).await,
        &settled.record_id,
    );
    assert_eq!(ended[3], Scalar::Integer(1));
    assert_eq!(ended[6], text("withdrawn"));
    assert!(matches!(ended[11], Scalar::Integer(at) if at > 1_500_000_000_000));
    assert_eq!(count(&store, &identity, REFLECTION_MEMORY, PAST).await, 0);

    // The owner's next revision ends the review, and the row reads as the
    // owner wrote it again.
    let revise = Change::Revise {
        scope: None,
        expected: expected(&settled),
        body: preference("Answer briefly and plainly", records::Review::Established),
        evidence: vec![cite("message-1", EvidenceUse::Endorsement)],
    };
    apply(&store, &identity, "revise", revise).await;
    let revised = row(
        &rows(&store, &identity, REFLECTION_MEMORY, NOW).await,
        &settled.record_id,
    );
    assert_eq!(revised[6], text("active"));
    assert_eq!(revised[11], Scalar::Null);
    store.retire(&identity).await.unwrap();
}
