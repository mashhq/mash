use super::*;

#[tokio::test]
#[ignore = "requires disposable PostgreSQL via MASH_TEST_POSTGRES_URL"]
async fn postgres_archive_statistics_include_uncommitted_rows_and_preserve_rollback() {
    let (store, source, _, _dir) = fixture().await;
    sqlx::query("ANALYZE mash.messages")
        .execute(&store.pool)
        .await
        .unwrap();
    let baseline: i32 = sqlx::query_scalar("SELECT count(*)::integer FROM mash.messages")
        .fetch_one(&store.pool)
        .await
        .unwrap();
    let mut transaction = store.write(&source).await.unwrap();
    crate::history::writing::begin_chat(&mut transaction, &source, &chat())
        .await
        .unwrap();
    sqlx::query("WITH metadata AS (INSERT INTO mash.messages(group_id,node_id,id,chat_id,ordinal,role,dialogue_characters,has_dialogue,projection_present) SELECT $1,$2,'message-'||n,'chat',n,'assistant',4,true,true FROM generate_series(0,9999) n RETURNING group_id,node_id,id) INSERT INTO mash.message_payloads(group_id,node_id,id,content,projection) SELECT group_id,node_id,id,convert_to('body','UTF8'),convert_to('body','UTF8') FROM metadata")
        .bind(&source.group_id).bind(&source.node_id).execute(&mut *transaction).await.unwrap();
    let mut analyze_at = 10_000;
    importing::refresh_statistics(&mut transaction, 9_999, &mut analyze_at)
        .await
        .unwrap();
    assert_eq!(analyze_at, 10_000);
    importing::refresh_statistics(&mut transaction, 10_000, &mut analyze_at)
        .await
        .unwrap();
    assert_eq!(analyze_at, 20_000);
    let estimate: f32 =
        sqlx::query_scalar("SELECT reltuples FROM pg_class WHERE oid='mash.messages'::regclass")
            .fetch_one(&mut *transaction)
            .await
            .unwrap();
    assert!(f64::from(estimate) >= f64::from(baseline) + 9_000.0);
    let plan: Vec<String> = sqlx::query_scalar("EXPLAIN SELECT id FROM mash.messages WHERE group_id=$1 AND node_id=$2 AND chat_id=$3 ORDER BY ordinal")
        .bind(&source.group_id).bind(&source.node_id).bind("absent-chat")
        .fetch_all(&mut *transaction).await.unwrap();
    assert!(
        plan.iter()
            .any(|line| line.contains("Index Cond:") && line.contains("chat_id")),
        "{plan:?}"
    );
    transaction.rollback().await.unwrap();
    assert!(
        store
            .chat_messages(&source, "chat")
            .await
            .unwrap()
            .is_empty()
    );
    clean(&store, &source).await;
}
