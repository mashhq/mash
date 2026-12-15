//! The person's reviews through the memory views: each review as a row, and
//! the columns that say how a record reads once its reviews apply.
use super::{apply, cite, expected, note, read, store, text};
use crate::{
    history::analytics::Scalar,
    records::{
        self, Change, EvidenceUse, NoteState, Review, Scope,
        review::{Action, Request, Target, Via},
    },
};

#[tokio::test]
#[ignore = "requires disposable PostgreSQL owner and restricted analytics reader URLs"]
#[expect(
    clippy::too_many_lines,
    reason = "one history is read through both views before and after the owner's revision"
)]
async fn postgres_analytics_memory_reviews_show_each_decision_and_how_the_record_reads() {
    let (store, identity) = store().await;
    let laptop = crate::shared::server::Identity {
        node_id: "laptop".into(),
        ..identity.clone()
    };
    store.admit(&laptop).await.unwrap();
    let create = |statement: &str, review, message: &str| Change::Create {
        scope: Scope::Personal,
        body: records::Body {
            review,
            details: records::Details::Preference {
                state: records::PreferenceState::Active,
                conditions: Vec::new(),
            },
            ..note(statement, NoteState::Active)
        },
        evidence: vec![cite(message, EvidenceUse::Endorsement)],
        on_duplicate: records::DuplicatePolicy::Report,
    };
    let unsure = create("Retry three times", Review::Candidate, "message-0");
    let unsure = apply(&store, &identity, "unsure", unsure).await;
    let settled = create("Answer briefly", Review::Established, "message-1");
    let settled = apply(&store, &identity, "settled", settled).await;
    let review = |receipt: &records::Receipt, action, operation: &str| Request {
        operation_id: operation.into(),
        record: Target {
            node_id: Some(identity.node_id.clone()),
            id: receipt.record_id.clone(),
            revision: receipt.revision,
        },
        action,
        related: None,
        via: Via::Dashboard,
        evidence: Vec::new(),
    };
    // The laptop reviews the first machine's records.
    let keep = review(&unsure, Action::Keep, "keep");
    store.review_record(&laptop, &keep).await.unwrap();
    let withdraw = review(&settled, Action::Withdraw, "withdraw");
    store.review_record(&laptop, &withdraw).await.unwrap();
    let nodes = [identity.node_id.clone()];
    let records = read(
        &store,
        &identity,
        &nodes,
        "SELECT body,state,review,effective_state,effective_review,review_action,reviewed_at IS NOT NULL FROM memory_records ORDER BY body",
    )
    .await;
    // What the owner wrote stays beside how the record now reads.
    let row = |body, state, review, action| {
        vec![
            text(body),
            text("active"),
            text(review),
            text(state),
            text("established"),
            text(action),
            Scalar::Boolean(true),
        ]
    };
    assert_eq!(
        records,
        [
            row("Answer briefly", "withdrawn", "established", "withdraw"),
            row("Retry three times", "active", "candidate", "keep"),
        ]
    );
    let reviews = read(
        &store,
        &identity,
        &nodes,
        "SELECT r.body,d.action,d.via,d.reviewer_machine,d.applies,d.machine=r.machine,d.related_machine IS NULL AS unpaired FROM memory_reviews d JOIN memory_records r ON (r.source_id,r.id)=(d.source_id,d.record_id) ORDER BY r.body",
    )
    .await;
    let decided = |body, action, applies| {
        vec![
            text(body),
            text(action),
            text("dashboard"),
            text("laptop"),
            Scalar::Boolean(applies),
            Scalar::Boolean(true),
            // Not a pair: no other record's machine.
            Scalar::Boolean(true),
        ]
    };
    assert_eq!(
        reviews,
        [
            decided("Answer briefly", "withdraw", true),
            decided("Retry three times", "keep", true),
        ]
    );

    // The owner's next revision leaves the review as history: it no longer
    // applies, and the record reads as written again.
    let revise = Change::Revise {
        scope: None,
        expected: expected(&settled),
        body: records::Body {
            details: records::Details::Preference {
                state: records::PreferenceState::Active,
                conditions: Vec::new(),
            },
            ..note("Answer briefly, with the reason", NoteState::Active)
        },
        evidence: vec![cite("message-1", EvidenceUse::Endorsement)],
    };
    apply(&store, &identity, "revise", revise).await;
    let after = read(
        &store,
        &identity,
        &nodes,
        "SELECT r.effective_state,r.review_action,d.applies FROM memory_records r JOIN memory_reviews d ON (d.source_id,d.record_id)=(r.source_id,r.id) WHERE r.body LIKE 'Answer%'",
    )
    .await;
    assert_eq!(
        after,
        [vec![text("active"), Scalar::Null, Scalar::Boolean(false)]]
    );
    // Forgetting the record removes its reviews from the view with it.
    let forget = Change::Forget {
        expected: expected(&unsure),
    };
    apply(&store, &identity, "forget", forget).await;
    let left = read(
        &store,
        &identity,
        &nodes,
        "SELECT count(*) FROM memory_reviews WHERE applies",
    )
    .await;
    assert_eq!(left, [vec![Scalar::Integer(0)]]);
}
