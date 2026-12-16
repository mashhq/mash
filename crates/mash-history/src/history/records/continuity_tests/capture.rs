use super::*;

#[tokio::test]
#[ignore = "requires disposable PostgreSQL via MASH_TEST_POSTGRES_URL"]
async fn postgres_records_capture_cursor_reaches_work_beyond_completed_pages() {
    let (store, identity) = fixture().await;
    let mut transaction = store.write(&identity).await.unwrap();
    sqlx::query("DELETE FROM mash.chats WHERE group_id=$1 AND node_id=$2")
        .bind(&identity.group_id)
        .bind(&identity.node_id)
        .execute(&mut *transaction)
        .await
        .unwrap();
    sqlx::query("INSERT INTO mash.chats(group_id,node_id,id,provider,repository,updated_at,fingerprint)
        SELECT $1,$2,'history-'||lpad(n::text,3,'0'),'codex','repo',1000,repeat('a',64) FROM generate_series(0,100) n")
        .bind(&identity.group_id).bind(&identity.node_id).execute(&mut *transaction).await.unwrap();
    let scope = Scope::Repository {
        identity: "repo".into(),
    };
    sqlx::query("INSERT INTO mash.record_checkpoints(group_id,node_id,scope,chat_id,source_fingerprint)
        SELECT $1,$2,$3,'history-'||lpad(n::text,3,'0'),repeat('a',64) FROM generate_series(0,99) n")
        .bind(&identity.group_id).bind(&identity.node_id).bind(records::encode(&scope).unwrap())
        .execute(&mut *transaction).await.unwrap();
    transaction.commit().await.unwrap();
    let policy = records::capture::Policy {
        enabled: true,
        backfill_since: Some(1000),
    };
    let mut request = records::capture::Request {
        backfill: true,
        ..Default::default()
    };
    let first = store
        .record_capture(&identity, &policy, &request)
        .await
        .unwrap();
    assert!(first.backfill.is_none());
    assert_eq!(first.next_offset, Some(100));
    request.offset = 100;
    let last = store
        .record_capture(&identity, &policy, &request)
        .await
        .unwrap()
        .backfill
        .unwrap();
    assert_eq!(last.chat_id, "history-100");
    store
        .extract_records(
            &identity,
            &records::extraction::Request {
                operation_id: "last-review".into(),
                scope,
                chat_id: last.chat_id,
                source_fingerprint: last.source_fingerprint,
                records: Vec::new(),
            },
        )
        .await
        .unwrap();
    let done = store
        .record_capture(&identity, &policy, &request)
        .await
        .unwrap();
    assert!(done.backfill.is_none());
    assert!(done.next_offset.is_none());
    request.backfill = false;
    assert!(
        store
            .record_capture(&identity, &policy, &request)
            .await
            .unwrap()
            .backfill
            .is_none()
    );
    store.retire(&identity).await.unwrap();
}
