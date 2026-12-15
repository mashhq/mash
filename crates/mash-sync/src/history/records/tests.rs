use super::*;
use crate::history::tests::{chat, message};
use crate::role::Role;
use records::{Body, Change, Citation, Details, Expected, Get, Mutation, NoteState, Review, Scope};

pub(in crate::history) fn body(statement: &str) -> Body {
    Body {
        statement: statement.into(),
        rationale: String::new(),
        review: Review::Established,
        details: Details::Note {
            state: NoteState::Active,
        },
        effective_at: None,
        recorded_by: "test".into(),
        icon: None,
    }
}

pub(in crate::history) fn citation(id: &str) -> Citation {
    Citation {
        message_id: id.into(),
        session_id: None,
        quote: format!("content {id}"),
        purpose: records::EvidenceUse::Endorsement,
        expected_fingerprint: None,
    }
}

#[tokio::test]
#[ignore = "requires disposable PostgreSQL via MASH_TEST_POSTGRES_URL"]
#[expect(
    clippy::too_many_lines,
    reason = "one transaction sequence checks durable receipts, revisions, confirmations, supersession and privacy deletion"
)]
async fn postgres_records_mutations_replay_scope_endorsement_and_forget() {
    let store = HistoryStore::open(&std::env::var("MASH_TEST_POSTGRES_URL").unwrap())
        .await
        .unwrap();
    let identity = Identity {
        group_id: crate::history::token().unwrap(),
        node_id: "memory-writer".into(),
        generation: String::new(),
        dimensions: 384,
    };
    store.admit(&identity).await.unwrap();
    let mut transaction = store.write(&identity).await.unwrap();
    crate::history::replace_chat(
        &mut transaction,
        &identity,
        &chat(),
        &[
            message("first", 0, Role::User),
            message("second", 1, Role::User),
            message("agent", 2, Role::Assistant),
        ],
    )
    .await
    .unwrap();
    transaction.commit().await.unwrap();
    let create = Mutation {
        operation_id: "create".into(),
        change: Change::Create {
            scope: Scope::Personal,
            body: body("Prefer careful tests"),
            evidence: vec![citation("first")],
            on_duplicate: records::DuplicatePolicy::Report,
        },
    };
    let saved = store.mutate_record(&identity, &create).await.unwrap();
    let replayed = store.mutate_record(&identity, &create).await.unwrap();
    assert_eq!(saved.record_id, replayed.record_id);
    let revision: i64 = sqlx::query_scalar(
        "SELECT record_revision FROM mash.machines WHERE group_id=$1 AND node_id=$2",
    )
    .bind(&identity.group_id)
    .bind(&identity.node_id)
    .fetch_one(&store.pool)
    .await
    .unwrap();
    assert_eq!(revision, 1);
    let mut changed = create.clone();
    changed.change = Change::Forget {
        expected: Expected {
            id: saved.record_id.clone(),
            revision: 1,
        },
    };
    assert!(store.mutate_record(&identity, &changed).await.is_err());
    let mut duplicate = create.clone();
    duplicate.operation_id = "duplicate".into();
    assert!(store.mutate_record(&identity, &duplicate).await.is_err());
    if let Change::Create { on_duplicate, .. } = &mut duplicate.change {
        *on_duplicate = records::DuplicatePolicy::Reuse;
    }
    assert!(
        store
            .mutate_record(&identity, &duplicate)
            .await
            .unwrap()
            .reused
    );
    let request = Get {
        id: saved.record_id.clone(),
        history: true,
        ..Default::default()
    };
    let invalid = Mutation {
        operation_id: "invalid".into(),
        change: Change::Revise {
            scope: None,
            expected: Expected {
                id: saved.record_id.clone(),
                revision: 1,
            },
            body: body("Changed"),
            evidence: vec![citation("agent")],
        },
    };
    assert!(store.mutate_record(&identity, &invalid).await.is_err());
    assert_eq!(
        store
            .get_record(&identity, &request)
            .await
            .unwrap()
            .current_revision,
        1
    );
    let confirm = Mutation {
        operation_id: "confirm".into(),
        change: Change::Confirm {
            expected: Expected {
                id: saved.record_id.clone(),
                revision: 1,
            },
            evidence: vec![citation("second")],
        },
    };
    store.mutate_record(&identity, &confirm).await.unwrap();
    let record = store.get_record(&identity, &request).await.unwrap();
    assert_eq!(record.revisions[0].confirmations, 1);
    assert_eq!(record.revisions[0].evidence.len(), 2);
    let revise = Mutation {
        operation_id: "revise".into(),
        change: Change::Revise {
            scope: None,
            expected: Expected {
                id: saved.record_id.clone(),
                revision: 1,
            },
            body: body("Prefer careful testing"),
            evidence: vec![citation("first")],
        },
    };
    assert_eq!(
        store
            .mutate_record(&identity, &revise)
            .await
            .unwrap()
            .revision,
        2
    );
    assert!(
        store
            .mutate_record(
                &identity,
                &Mutation {
                    operation_id: "stale".into(),
                    ..revise
                }
            )
            .await
            .is_err()
    );
    let supersede = Mutation {
        operation_id: "supersede".into(),
        change: Change::Supersede {
            scope: None,
            expected: Expected {
                id: saved.record_id.clone(),
                revision: 2,
            },
            body: body("Prefer explicit coverage"),
            evidence: vec![citation("second")],
        },
    };
    let successor = store.mutate_record(&identity, &supersede).await.unwrap();
    assert_eq!(successor.related.unwrap().revision, 3);
    let previous = store.get_record(&identity, &request).await.unwrap();
    assert!(previous.revisions[0].body.details.superseded());
    assert_eq!(previous.revisions.len(), 3);
    assert_eq!(previous.links.len(), 1);
    let forget = Mutation {
        operation_id: "forget".into(),
        change: Change::Forget {
            expected: Expected {
                id: saved.record_id.clone(),
                revision: 3,
            },
        },
    };
    assert_eq!(
        store
            .mutate_record(&identity, &forget)
            .await
            .unwrap()
            .revision,
        4
    );
    assert!(store.get_record(&identity, &request).await.is_err());
    let replayed = store.mutate_record(&identity, &create).await.unwrap();
    assert_eq!(replayed.record_id, saved.record_id);
    assert!(store.get_record(&identity, &request).await.is_err());
    let count: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM mash.record_evidence WHERE group_id=$1 AND record_id=$2",
    )
    .bind(&identity.group_id)
    .bind(&saved.record_id)
    .fetch_one(&store.pool)
    .await
    .unwrap();
    assert_eq!(count, 0);
    let removed = store.forget(&identity, "chat").await.unwrap();
    assert!(removed.forgotten);
    assert!(
        store
            .get_record(
                &identity,
                &Get {
                    id: successor.record_id,
                    ..Default::default()
                }
            )
            .await
            .is_err()
    );
    let count: i64 =
        sqlx::query_scalar("SELECT count(*) FROM mash.record_evidence WHERE group_id=$1")
            .bind(&identity.group_id)
            .fetch_one(&store.pool)
            .await
            .unwrap();
    assert_eq!(count, 0);
    sqlx::query("DELETE FROM mash.machines WHERE group_id=$1")
        .bind(&identity.group_id)
        .execute(&store.pool)
        .await
        .unwrap();
}
