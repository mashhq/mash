use super::*;
use crate::{
    history::{
        HistoryStore,
        tests::{chat, message},
    },
    role::Role,
    shared::{protocol::MessageRecord, server::Identity},
};
use mash_storage::records::{self, Body, Details, NoteState, Review, Scope};
mod bulk;
mod generated;
mod memory;
mod planning;
mod projects;
mod sources;

async fn fixture() -> (HistoryStore, Identity, Identity, tempfile::TempDir) {
    let store = HistoryStore::open(&std::env::var("MASH_TEST_POSTGRES_URL").unwrap())
        .await
        .unwrap();
    let source = Identity {
        group_id: crate::history::token().unwrap(),
        node_id: "source".into(),
        generation: String::new(),
        dimensions: 384,
    };
    let target = Identity {
        node_id: "target".into(),
        ..source.clone()
    };
    store.admit(&source).await.unwrap();
    store.admit(&target).await.unwrap();
    (store, source, target, tempfile::tempdir().unwrap())
}

async fn populate(store: &HistoryStore, identity: &Identity) -> records::Mutation {
    let mut transaction = store.write(identity).await.unwrap();
    let mut answer = message("answer", 1, Role::Assistant);
    answer.context = crate::message_context::MessageContext::Parent {
        id: "prompt".into(),
    };
    let mut prompt = message("prompt", 0, Role::User);
    prompt.context = crate::message_context::MessageContext::Root;
    crate::history::replace_chat(&mut transaction, identity, &chat(), &[prompt, answer])
        .await
        .unwrap();
    sqlx::query("UPDATE mash.chats SET source_session='native-session',ssh_copy=true WHERE group_id=$1 AND node_id=$2")
        .bind(&identity.group_id).bind(&identity.node_id).execute(&mut *transaction).await.unwrap();
    sqlx::query("INSERT INTO mash.ingestion_scans(group_id,node_id,id,provider,interpretation_version,authoritative,complete,start_sequence) VALUES($1,$2,'old-scan','codex',1,true,NULL,100)")
        .bind(&identity.group_id).bind(&identity.node_id).execute(&mut *transaction).await.unwrap();
    crate::history::ingestion::head::commit(&mut transaction, identity, 4, true)
        .await
        .unwrap();
    transaction.commit().await.unwrap();
    let create = records::Mutation {
        operation_id: "remember".into(),
        change: records::Change::Create {
            scope: Scope::Personal,
            body: Body {
                statement: "Preserve the complete history".into(),
                rationale: String::new(),
                review: Review::Established,
                details: Details::Note {
                    state: NoteState::Active,
                },
                effective_at: None,
                recorded_by: "test".into(),
                icon: None,
            },
            evidence: vec![records::Citation {
                message_id: "prompt".into(),
                session_id: None,
                quote: "content prompt".into(),
                purpose: records::EvidenceUse::Endorsement,
                expected_fingerprint: None,
            }],
            on_duplicate: records::DuplicatePolicy::Report,
        },
    };
    store.mutate_record(identity, &create).await.unwrap();
    create
}

async fn clean(store: &HistoryStore, identity: &Identity) {
    sqlx::query("DELETE FROM mash.machines WHERE group_id=$1")
        .bind(&identity.group_id)
        .execute(&store.pool)
        .await
        .unwrap();
}

#[tokio::test]
#[ignore = "requires disposable PostgreSQL via MASH_TEST_POSTGRES_URL"]
async fn postgres_archive_round_trip_preserves_canonical_identity_and_memory_receipts() {
    let (store, source, target, dir) = fixture().await;
    let mutation = populate(&store, &source).await;
    // The machine's own review of its record travels with it.
    let saved = store.mutate_record(&source, &mutation).await.unwrap();
    let review = records::review::Request {
        operation_id: "still-holds".into(),
        record: records::review::Target {
            node_id: None,
            id: saved.record_id,
            revision: saved.revision,
        },
        action: records::review::Action::StillHolds,
        related: None,
        via: records::review::Via::Dashboard,
        evidence: Vec::new(),
    };
    store.review_record(&source, &review).await.unwrap();
    let original = store.head(&source).await.unwrap().unwrap();
    let target_instance = sqlx::query_scalar::<_, String>(
        "SELECT instance FROM mash.machines WHERE group_id=$1 AND node_id=$2",
    )
    .bind(&target.group_id)
    .bind(&target.node_id)
    .fetch_one(&store.pool)
    .await
    .unwrap();
    let path = dir.path().join("history.ndjson");
    let manifest = store.export_archive(&source, &path).await.unwrap();
    assert_eq!((manifest.chats, manifest.messages), (1, 2));
    let request = protocol::Import {
        operation_id: "restore".into(),
        digest: manifest.digest,
    };
    let receipt = store
        .import_archive(&target, &request, &path)
        .await
        .unwrap();
    crate::history::tests::message_analytics::assert_projection(&store, &target).await;
    assert_eq!(receipt.instance, target_instance);
    assert_ne!(receipt.instance, original.instance);
    assert_eq!(
        store
            .import_archive(&target, &request, &path)
            .await
            .unwrap(),
        receipt
    );
    let messages: Vec<MessageRecord> = store.chat_messages(&target, "chat").await.unwrap();
    assert_eq!(messages[1].context.parent(), Some("prompt"));
    assert_eq!(messages[0].content, "content prompt");
    let restored = store.head(&target).await.unwrap().unwrap();
    assert_eq!(
        restored.source_coverage.unwrap().completeness,
        mash_ingest::certificate::Completeness::Pending
    );
    let old = store.mutate_record(&source, &mutation).await.unwrap();
    let new = store.mutate_record(&target, &mutation).await.unwrap();
    assert_eq!(old.record_id, new.record_id);
    assert_eq!(old.revision, new.revision);
    let record = store
        .get_record(
            &target,
            &records::Get {
                id: new.record_id,
                ..Default::default()
            },
        )
        .await
        .unwrap();
    assert!(record.revisions[0].evidence_current);
    // The restored review is this machine's now, and its receipt replays.
    assert_eq!(record.reviews.len(), 1);
    assert_eq!(record.reviews[0].reviewer_node, target.node_id);
    let replayed = store.review_record(&target, &review).await.unwrap();
    assert_eq!(replayed.revision, new.revision);
    let sequence: i64 = sqlx::query_scalar(
        "SELECT ingestion_sequence FROM mash.machines WHERE group_id=$1 AND node_id=$2",
    )
    .bind(&target.group_id)
    .bind(&target.node_id)
    .fetch_one(&store.pool)
    .await
    .unwrap();
    assert_eq!(sequence, 0);
    let command = mash_ingest::ingestion::Command::StartScan {
        scan: "new-scan".into(),
        provider: crate::provider::Provider::Codex,
        interpretation_version: mash_ingest::certificate::interpretation_version(
            crate::provider::Provider::Codex,
        ),
        authoritative: true,
        cutoff_modified_ns: None,
        selection: mash_ingest::ingestion::Selection::Everything,
    };
    let upload =
        mash_ingest::ingestion::Upload::new("new-installation".into(), 1, command).unwrap();
    store.ingest(&target, &upload).await.unwrap();
    let latest: String = sqlx::query_scalar("SELECT id FROM mash.ingestion_scans WHERE group_id=$1 AND node_id=$2 ORDER BY start_sequence DESC LIMIT 1").bind(&target.group_id).bind(&target.node_id).fetch_one(&store.pool).await.unwrap();
    assert_eq!(latest, "new-scan");
    clean(&store, &source).await;
}

#[tokio::test]
#[ignore = "requires disposable PostgreSQL via MASH_TEST_POSTGRES_URL"]
async fn postgres_archive_failed_import_rolls_back_and_rejects_reuse_or_existing_history() {
    let (store, source, target, dir) = fixture().await;
    populate(&store, &source).await;
    let path = dir.path().join("history.ndjson");
    let manifest = store.export_archive(&source, &path).await.unwrap();
    let request = protocol::Import {
        operation_id: "restore".into(),
        digest: manifest.digest.clone(),
    };
    let bad = dir.path().join("truncated.ndjson");
    let mut bytes = tokio::fs::read(&path).await.unwrap();
    bytes.truncate(bytes.len() - 5);
    tokio::fs::write(&bad, bytes).await.unwrap();
    assert!(store.import_archive(&target, &request, &bad).await.is_err());
    assert_eq!(store.counts(&target).await.unwrap().messages, 0);
    crate::history::tests::message_analytics::assert_projection(&store, &target).await;
    assert!(store.head(&target).await.unwrap().is_none());
    let receipt = store
        .import_archive(&target, &request, &path)
        .await
        .unwrap();
    let altered = protocol::Import {
        digest: "a".repeat(64),
        ..request.clone()
    };
    assert!(
        store
            .import_archive(&target, &altered, &path)
            .await
            .is_err()
    );
    let new_operation = protocol::Import {
        operation_id: "different".into(),
        ..request.clone()
    };
    assert!(
        store
            .import_archive(&target, &new_operation, &path)
            .await
            .is_err()
    );
    assert!(
        store
            .import_archive(&source, &request, &path)
            .await
            .is_err()
    );
    assert_eq!(
        store
            .import_archive(&target, &request, &path)
            .await
            .unwrap(),
        receipt
    );
    clean(&store, &source).await;
}

#[tokio::test]
#[ignore = "requires disposable PostgreSQL via MASH_TEST_POSTGRES_URL"]
async fn postgres_archive_concurrent_imports_have_one_atomic_receipt() {
    let (store, source, target, dir) = fixture().await;
    populate(&store, &source).await;
    let path = dir.path().join("history.ndjson");
    let manifest = store.export_archive(&source, &path).await.unwrap();
    let request = protocol::Import {
        operation_id: "restore".into(),
        digest: manifest.digest,
    };
    let (one, two) = tokio::join!(
        store.import_archive(&target, &request, &path),
        store.import_archive(&target, &request, &path)
    );
    assert_eq!(one.unwrap(), two.unwrap());
    let receipts: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM mash.archive_imports WHERE group_id=$1 AND node_id=$2",
    )
    .bind(&target.group_id)
    .bind(&target.node_id)
    .fetch_one(&store.pool)
    .await
    .unwrap();
    assert_eq!(receipts, 1);
    crate::history::tests::message_analytics::assert_projection(&store, &target).await;
    clean(&store, &source).await;
}
