//! The person's corrections in PostgreSQL: written against the revision the
//! page read, answered from their receipt when repeated, kept as the chat's
//! latest annotation while the model writes the same content again, counted
//! as the person's in the views, given up once the chat changes, and gone
//! with their receipts when the chat is forgotten.
use super::tests::{facts, fingerprint, kept, rows, stored, text};
use super::*;
use crate::history::analytics::Scalar;
use crate::history::{
    replace_chat,
    tests::{chat, message},
};
use crate::role::Role;
use crate::shared::protocol::annotations::{Correct, Correction, Outcome, WRONG};

fn correct(operation: &str, revision: &str, correction: Correction) -> Correct {
    Correct {
        operation_id: operation.into(),
        node_id: String::new(),
        chat_id: "chat".into(),
        revision: revision.into(),
        correction,
    }
}

async fn shown(store: &HistoryStore, identity: &Identity) -> Annotation {
    store
        .chat_annotation(identity, "chat", Annotator::ChatFacets)
        .await
        .unwrap()
        .unwrap()
}

#[tokio::test]
#[ignore = "requires disposable PostgreSQL and restricted analytics reader"]
#[expect(
    clippy::too_many_lines,
    reason = "one correction's whole life, in order"
)]
async fn postgres_corrections_win_until_the_chat_changes_and_follow_forget() {
    let url = std::env::var("MASH_TEST_POSTGRES_URL").unwrap();
    let reader = std::env::var("MASH_TEST_ANALYTICS_POSTGRES_URL").unwrap();
    let store = HistoryStore::open_with_analytics(&url, &reader)
        .await
        .unwrap();
    let identity = crate::history::node_identity(&crate::history::token().unwrap(), "corrected");
    store.admit(&identity).await.unwrap();
    let mut transaction = store.write(&identity).await.unwrap();
    replace_chat(
        &mut transaction,
        &identity,
        &chat(),
        &[
            message("ask", 0, Role::User),
            message("reply", 1, Role::Assistant),
            message("confirm", 2, Role::User),
        ],
    )
    .await
    .unwrap();
    transaction.commit().await.unwrap();
    fingerprint(&store, &identity, "first").await;
    let facts = facts();
    assert!(
        store
            .keep_annotation(&identity, kept("first", Ok(&facts)))
            .await
            .unwrap()
    );
    let model = shown(&store, &identity).await;
    assert_eq!(model.source, Source::Model);

    // The outcome changed against the revision the page read.
    let abandoned = Correction::Outcome {
        value: Outcome::Abandoned,
    };
    let first = store
        .correct_annotation(
            &identity,
            &correct("op-1", &model.revision, abandoned.clone()),
        )
        .await
        .unwrap();
    let person = shown(&store, &identity).await;
    assert_eq!(person.source, Source::Person);
    assert_eq!(person.revision, first);
    assert_eq!(person.state, State::Current);
    assert_eq!(
        person.facts[1].claim,
        Claim::Outcome {
            value: Outcome::Abandoned
        }
    );
    assert_eq!(person.facts.len(), facts.len());
    assert_eq!(stored(&store, &identity).await, (2, 8));
    // Repeated, it answers from its receipt and writes nothing.
    let again = store
        .correct_annotation(&identity, &correct("op-1", &model.revision, abandoned))
        .await
        .unwrap();
    assert_eq!(again, first);
    assert_eq!(stored(&store, &identity).await, (2, 8));
    let different = store
        .correct_annotation(
            &identity,
            &correct("op-1", &model.revision, Correction::Wrong {}),
        )
        .await
        .unwrap_err();
    assert_eq!(different.error.kind, crate::ErrorKind::Conflict);
    // A page that read the notes before the correction is refused.
    let stale = store
        .correct_annotation(
            &identity,
            &correct("op-2", &model.revision, Correction::Wrong {}),
        )
        .await
        .unwrap_err();
    assert_eq!(stale.error.kind, crate::ErrorKind::Conflict);

    // The model writing the same content again, by this version or a newer
    // one, does not replace the person's.
    assert!(
        store
            .keep_annotation(&identity, kept("first", Ok(&facts)))
            .await
            .unwrap()
    );
    let mut newer = kept("first", Ok(&facts));
    newer.annotator_version = 2;
    assert!(store.keep_annotation(&identity, newer).await.unwrap());
    assert_eq!(shown(&store, &identity).await.revision, first);
    let wanted = [ChatRef {
        node_id: identity.node_id.clone(),
        chat_id: "chat".into(),
    }];
    let plan = store
        .annotation_plan(
            &identity.group_id,
            &wanted,
            Annotator::ChatFacets,
            3,
            "fixture/model",
        )
        .await
        .unwrap();
    assert_eq!(plan[0].status.as_deref(), Some("ok"));
    assert_eq!(
        rows(
            &store,
            &identity,
            "SELECT source,state,outcome,friction_count FROM annotations WHERE latest"
        )
        .await,
        [vec![
            text("person"),
            text("current"),
            text("abandoned"),
            Scalar::Integer(1)
        ]]
    );

    // A friction moment removed, then the whole of it marked wrong.
    let removed = store
        .correct_annotation(
            &identity,
            &correct("op-3", &first, Correction::Remove { fact: 2 }),
        )
        .await
        .unwrap();
    assert_eq!(
        rows(
            &store,
            &identity,
            "SELECT count(*) FROM annotation_facts WHERE latest AND facet='friction'"
        )
        .await,
        [vec![Scalar::Integer(0)]]
    );
    assert_eq!(
        rows(
            &store,
            &identity,
            "SELECT DISTINCT source FROM annotation_facts WHERE latest"
        )
        .await,
        [vec![text("person")]]
    );
    store
        .correct_annotation(&identity, &correct("op-4", &removed, Correction::Wrong {}))
        .await
        .unwrap();
    let wrong = shown(&store, &identity).await;
    assert_eq!(wrong.state, State::Excluded);
    assert_eq!(wrong.reason.as_deref(), Some(WRONG));
    assert_eq!(wrong.facts.len(), 0);
    let plan = store
        .annotation_plan(
            &identity.group_id,
            &wanted,
            Annotator::ChatFacets,
            1,
            "fixture/model",
        )
        .await
        .unwrap();
    assert_eq!(plan[0].status.as_deref(), Some("excluded"));
    let refused = store
        .correct_annotation(
            &identity,
            &correct("op-5", &wrong.revision, Correction::Remove { fact: 0 }),
        )
        .await
        .unwrap_err();
    assert_eq!(refused.error.kind, crate::ErrorKind::Usage);

    // Once the chat changes the person's notes are stale, and the model's
    // for the new content are the chat's.
    fingerprint(&store, &identity, "second").await;
    assert_eq!(shown(&store, &identity).await.state, State::Stale);
    let stale = store
        .correct_annotation(
            &identity,
            &correct(
                "op-6",
                &shown(&store, &identity).await.revision,
                Correction::Wrong {},
            ),
        )
        .await
        .unwrap_err();
    assert_eq!(stale.error.kind, crate::ErrorKind::Usage);
    assert!(
        store
            .keep_annotation(&identity, kept("second", Ok(&facts)))
            .await
            .unwrap()
    );
    let model = shown(&store, &identity).await;
    assert_eq!((model.source, model.state), (Source::Model, State::Current));

    // Forgetting the chat deletes the corrections and their receipts.
    let mut transaction = store.write(&identity).await.unwrap();
    forget_annotations(&mut transaction, &identity, "chat")
        .await
        .unwrap();
    transaction.commit().await.unwrap();
    assert_eq!(stored(&store, &identity).await, (0, 0));
    let receipts: i64 =
        sqlx::query_scalar("SELECT count(*) FROM mash.annotation_operations WHERE group_id=$1")
            .bind(&identity.group_id)
            .fetch_one(&store.pool)
            .await
            .unwrap();
    assert_eq!(receipts, 0);
}
