use super::{
    HistoryStore, Identity, records,
    tests::{body, citation},
};
use crate::{
    history::tests::{chat, message},
    role::Role,
};
use records::{Change, Expected, Get, Mutation, Scope};

#[tokio::test]
#[ignore = "requires disposable PostgreSQL via MASH_TEST_POSTGRES_URL"]
async fn postgres_records_concurrent_retries_and_revision_conflicts() {
    let history = HistoryStore::open(&std::env::var("MASH_TEST_POSTGRES_URL").unwrap())
        .await
        .unwrap();
    let identity = Identity {
        group_id: crate::history::token().unwrap(),
        node_id: "memory-race".into(),
        generation: String::new(),
        dimensions: 384,
    };
    history.admit(&identity).await.unwrap();
    let mut transaction = history.write(&identity).await.unwrap();
    crate::history::replace_chat(
        &mut transaction,
        &identity,
        &chat(),
        &[message("prompt", 0, Role::User)],
    )
    .await
    .unwrap();
    transaction.commit().await.unwrap();
    let create = Mutation {
        operation_id: "create".into(),
        change: Change::Create {
            scope: Scope::Personal,
            body: body("Initial note"),
            evidence: vec![citation("prompt")],
            on_duplicate: records::DuplicatePolicy::Report,
        },
    };
    let (left, right) = tokio::join!(
        history.mutate_record(&identity, &create),
        history.mutate_record(&identity, &create)
    );
    let saved = left.unwrap();
    assert_eq!(saved.record_id, right.unwrap().record_id);
    let revise = |operation: &str| Mutation {
        operation_id: operation.into(),
        change: Change::Revise {
            scope: None,
            expected: Expected {
                id: saved.record_id.clone(),
                revision: 1,
            },
            body: body(operation),
            evidence: vec![citation("prompt")],
        },
    };
    let first = revise("first edit");
    let second = revise("second edit");
    let (left, right) = tokio::join!(
        history.mutate_record(&identity, &first),
        history.mutate_record(&identity, &second)
    );
    assert_ne!(left.is_ok(), right.is_ok());
    let winner = if left.is_ok() { &first } else { &second };
    let request = Get {
        id: saved.record_id,
        history: true,
        ..Default::default()
    };
    let current = history.get_record(&identity, &request).await.unwrap();
    assert_eq!(current.current_revision, 2);
    assert_eq!(current.revisions.len(), 2);
    assert_eq!(current.revisions[0].body.statement, winner.operation_id);
    assert_eq!(
        history
            .mutate_record(&identity, winner)
            .await
            .unwrap()
            .revision,
        2
    );
    let (revision, operations): (i64, i64) = sqlx::query_as("SELECT record_revision,(SELECT count(*) FROM mash.record_operations r WHERE r.group_id=m.group_id AND r.node_id=m.node_id) FROM mash.machines m WHERE group_id=$1 AND node_id=$2")
        .bind(&identity.group_id).bind(&identity.node_id).fetch_one(&history.pool).await.unwrap();
    assert_eq!((revision, operations), (2, 2));
    history.forget(&identity, "chat").await.unwrap();
    // An acknowledged operation remains replayable without recreating its
    // forgotten memory or retaining its statement in the receipt.
    assert_eq!(
        history
            .mutate_record(&identity, winner)
            .await
            .unwrap()
            .revision,
        2
    );
    assert!(history.get_record(&identity, &request).await.is_err());
    let revisions: i64 =
        sqlx::query_scalar("SELECT count(*) FROM mash.record_revisions WHERE group_id=$1")
            .bind(&identity.group_id)
            .fetch_one(&history.pool)
            .await
            .unwrap();
    assert_eq!(revisions, 0);
    sqlx::query("DELETE FROM mash.machines WHERE group_id=$1")
        .bind(&identity.group_id)
        .execute(&history.pool)
        .await
        .unwrap();
}
