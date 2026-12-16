//! Reviews of a pair of records, and whose words a review may rest on.
use super::{
    Action, AssertionRelation, Change, Expected, HistoryStore, Identity, MessageRecord, Reason,
    Receipt, Request, Review, Role, Target, Via, body, candidate, change, citation, machine,
    message, other, queue, read, records, refused, review, reviews, save, store,
};

/// Text a hook put on the user side of the chat.
fn hook() -> MessageRecord {
    MessageRecord {
        origin: mash_model::message_origin::MessageOrigin::Harness,
        ..message("hook", 1, Role::User)
    }
}

async fn chat_with(store: &HistoryStore, identity: &Identity, messages: &[MessageRecord]) {
    let mut transaction = store.write(identity).await.unwrap();
    crate::history::replace_chat(
        &mut transaction,
        identity,
        &crate::history::tests::chat(),
        messages,
    )
    .await
    .unwrap();
    transaction.commit().await.unwrap();
}

/// Two established records on one machine, linked as contradicting.
async fn conflict(store: &HistoryStore, owner: &Identity) -> (Expected, Expected) {
    let cached = save(store, owner, "cached", body("Cache for ten minutes")).await;
    let fresh = save(store, owner, "fresh", body("Never cache")).await;
    let link = Change::Link {
        expected: cached.clone(),
        target: fresh.clone(),
        relation: AssertionRelation::Contradicts,
    };
    change(store, owner, "link", link).await;
    (cached, fresh)
}

#[tokio::test]
#[ignore = "requires disposable PostgreSQL via MASH_TEST_POSTGRES_URL"]
async fn postgres_review_settles_a_conflict_for_one_record_or_for_both() {
    let store = store().await;
    let group = crate::history::token().unwrap();
    let laptop = machine(&store, &group, "laptop").await;
    let desktop = machine(&store, &group, "desktop").await;
    let (cached, fresh) = conflict(&store, &laptop).await;
    let found = queue(&store, &desktop).await;
    assert_eq!(found.items[0].reason, Reason::Conflict);
    assert_eq!(
        found.items[0].records[0].actions,
        [Action::Holds, Action::BothHold]
    );
    // A pair's review names the other record; a revision it moved past, a
    // record it is not linked to and a missing other record are refused, and
    // nothing of the refused review is written.
    let mut holds = review(&laptop, &fresh, Action::Holds, "holds");
    assert!(
        refused(&store, &desktop, &holds)
            .await
            .contains("other record")
    );
    holds.related = Some(Target {
        revision: 7,
        ..other(&cached)
    });
    assert!(
        refused(&store, &desktop, &holds)
            .await
            .contains("revision changed")
    );
    let lone = save(&store, &laptop, "lone", body("Use SSE")).await;
    holds.related = Some(other(&lone));
    assert!(
        refused(&store, &desktop, &holds)
            .await
            .contains("neither linked")
    );
    assert_eq!(reviews(&store, &group).await, Vec::new());

    // "This one holds": this record's review and the other's withdrawal
    // commit together.
    holds.related = Some(other(&cached));
    let receipt: Receipt = store.review_record(&desktop, &holds).await.unwrap();
    assert_eq!(receipt.related.unwrap().id, cached.id);
    assert_eq!(
        reviews(&store, &group).await,
        [
            ("withdraw".to_owned(), "Cache for ten minutes".to_owned(), 1),
            ("holds".to_owned(), "Never cache".to_owned(), 1),
        ]
    );
    let lost = read(&store, &laptop, &cached.id).await;
    assert!(super::super::validity::ended(
        &lost.revisions[0].body.details
    ));
    assert_eq!(
        lost.reviews[0].related_id.as_deref(),
        Some(fresh.id.as_str())
    );
    let won = read(&store, &laptop, &fresh.id).await;
    assert!(won.revisions[0].body.details.current() && !won.conflicted);
    assert_eq!(queue(&store, &laptop).await.total, 0);

    // Forgetting the record that held removes the review naming it from the
    // other record as well as its own.
    let forget = Change::Forget {
        expected: fresh.clone(),
    };
    change(&store, &laptop, "forget", forget).await;
    assert_eq!(reviews(&store, &group).await, Vec::new());
    let back = read(&store, &laptop, &cached.id).await;
    assert!(back.revisions[0].body.details.current());

    // "Both hold" on another machine's pair: neither is conflicted or queued
    // until one of them changes.
    let (cached, fresh) = conflict(&store, &desktop).await;
    assert_eq!(queue(&store, &laptop).await.total, 1);
    let mut both = review(&desktop, &cached, Action::BothHold, "both");
    both.related = Some(other(&fresh));
    store.review_record(&laptop, &both).await.unwrap();
    assert_eq!(queue(&store, &laptop).await.total, 0);
    assert!(!read(&store, &desktop, &cached.id).await.conflicted);
    assert!(!read(&store, &desktop, &fresh.id).await.conflicted);
    let revise = Change::Revise {
        scope: None,
        expected: fresh,
        body: body("Never cache search"),
        evidence: vec![citation("person")],
    };
    change(&store, &desktop, "revise", revise).await;
    assert_eq!(queue(&store, &laptop).await.total, 1);
    assert!(read(&store, &desktop, &cached.id).await.conflicted);
}

#[tokio::test]
#[ignore = "requires disposable PostgreSQL via MASH_TEST_POSTGRES_URL"]
async fn postgres_review_keeps_only_on_the_persons_own_words() {
    let store = store().await;
    let group = crate::history::token().unwrap();
    let laptop = machine(&store, &group, "laptop").await;
    let desktop = machine(&store, &group, "desktop").await;
    // A candidate that cites only a hook's text on the user side.
    chat_with(&store, &laptop, &[message("person", 0, Role::User), hook()]).await;
    let create = Change::Create {
        scope: records::Scope::Personal,
        body: candidate("Deploy on Fridays"),
        evidence: vec![records::Citation {
            purpose: records::EvidenceUse::Context,
            ..citation("hook")
        }],
        on_duplicate: records::DuplicatePolicy::Report,
    };
    let receipt = change(&store, &laptop, "hooked", create).await;
    let hooked = Expected {
        id: receipt.record_id,
        revision: receipt.revision,
    };
    // The dashboard's click is attribution, not the person's words.
    let found = queue(&store, &desktop).await;
    assert_eq!(found.items[0].records[0].actions, [Action::Withdraw]);
    let keep = review(&laptop, &hooked, Action::Keep, "keep");
    assert!(
        refused(&store, &desktop, &keep)
            .await
            .contains("through an agent")
    );
    // It may not claim a citation either, and an agent must bring one: the
    // person's own message on the reviewing machine, not a hook's.
    let mut claimed = keep.clone();
    claimed.evidence = vec![citation("person")];
    assert!(
        refused(&store, &desktop, &claimed)
            .await
            .contains("cites no message")
    );
    let mut agent = Request {
        via: Via::Agent,
        ..keep.clone()
    };
    assert!(
        refused(&store, &desktop, &agent)
            .await
            .contains("exactly one")
    );
    chat_with(
        &store,
        &desktop,
        &[message("person", 0, Role::User), hook()],
    )
    .await;
    agent.evidence = vec![citation("hook")];
    assert!(
        refused(&store, &desktop, &agent)
            .await
            .contains("person's own message")
    );
    agent.evidence = vec![citation("person")];
    store.review_record(&desktop, &agent).await.unwrap();
    let kept = read(&store, &laptop, &hooked.id).await;
    assert_eq!(kept.revisions[0].body.review, Review::Established);
    assert_eq!(kept.reviews[0].via, Via::Agent);

    // The same review through the record change an agent's tool sends.
    let other = save(&store, &laptop, "other", candidate("Retry three times")).await;
    let through = Change::Review {
        expected: other.clone(),
        node_id: Some("laptop".into()),
        decision: Action::Keep,
        target: None,
        evidence: vec![citation("person")],
    };
    change(&store, &desktop, "through", through).await;
    let kept = read(&store, &laptop, &other.id).await;
    assert_eq!(kept.revisions[0].body.review, Review::Established);

    // Forgetting the chat an agent's review cites takes the review with it,
    // on whichever machine the record is.
    store.forget(&desktop, "chat").await.unwrap();
    assert_eq!(reviews(&store, &group).await, Vec::new());
    let unkept = read(&store, &laptop, &hooked.id).await;
    assert_eq!(unkept.revisions[0].body.review, Review::Candidate);
}
