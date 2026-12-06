use super::*;
use sqlx::AssertSqlSafe;

const ROWS: i64 = 10_000;

async fn estimate(connection: &mut sqlx::PgConnection, table: &str) -> f64 {
    let rows: f32 = sqlx::query_scalar("SELECT reltuples FROM pg_class WHERE oid=$1::regclass")
        .bind(table)
        .fetch_one(connection)
        .await
        .unwrap();
    f64::from(rows)
}

/// The importer's per-chat reads must find one chat's messages by the chat key
/// and each payload by its full key. Reading the machine's whole payload index
/// for every message is what an unrefreshed payload table produces.
async fn assert_keyed(connection: &mut sqlx::PgConnection, identity: &Identity, statement: &str) {
    let plan: Vec<String> =
        sqlx::query_scalar(AssertSqlSafe(format!("EXPLAIN (COSTS OFF) {statement}")))
            .bind(&identity.group_id)
            .bind(&identity.node_id)
            .bind("chat-7")
            .fetch_all(connection)
            .await
            .unwrap();
    let conditions = |relation: &str| {
        let start = plan
            .iter()
            .position(|line| line.contains(relation) && line.contains("Scan"));
        start
            .and_then(|start| {
                plan[start + 1..]
                    .iter()
                    .find(|line| line.contains("Index Cond:"))
            })
            .cloned()
            .unwrap_or_default()
    };
    assert!(
        conditions(" on messages m").contains("chat_id"),
        "{plan:#?}"
    );
    assert!(
        conditions(" on message_payloads p").contains("id = m.id"),
        "{plan:#?}"
    );
    assert!(
        !plan
            .iter()
            .any(|line| line.contains("Seq Scan") || line.contains("Join Filter")),
        "{plan:#?}"
    );
}

#[tokio::test]
#[ignore = "requires disposable PostgreSQL via MASH_TEST_POSTGRES_URL"]
async fn postgres_archive_statistics_include_uncommitted_rows_and_preserve_rollback() {
    let (store, source, _, _dir) = fixture().await;
    sqlx::query("ANALYZE mash.messages")
        .execute(&store.pool)
        .await
        .unwrap();
    let mut transaction = store.write(&source).await.unwrap();
    let before = (
        estimate(&mut transaction, "mash.messages").await,
        estimate(&mut transaction, "mash.message_payloads").await,
    );
    sqlx::query("INSERT INTO mash.chats(group_id,node_id,id,provider) SELECT $1,$2,'chat-'||n,'codex' FROM generate_series(0,499) n")
        .bind(&source.group_id).bind(&source.node_id).execute(&mut *transaction).await.unwrap();
    sqlx::query("WITH metadata AS (INSERT INTO mash.messages(group_id,node_id,id,chat_id,ordinal,role,dialogue_characters,has_dialogue,projection_present) SELECT $1,$2,'message-'||n,'chat-'||(n%500),n/500,'assistant',4,true,true FROM generate_series(0,$3-1) n RETURNING group_id,node_id,id) INSERT INTO mash.message_payloads(group_id,node_id,id,content,projection) SELECT group_id,node_id,id,convert_to(repeat('body ',200),'UTF8'),convert_to('body','UTF8') FROM metadata")
        .bind(&source.group_id).bind(&source.node_id).bind(ROWS).execute(&mut *transaction).await.unwrap();
    // Payload rows above are the size of a short message. With token-sized rows
    // reading every payload is the cheaper plan, and the planner is right.
    let mut analyze_at = importing::FIRST_STATISTICS;
    importing::refresh_statistics(&mut transaction, analyze_at - 1, &mut analyze_at)
        .await
        .unwrap();
    assert_eq!(analyze_at, importing::FIRST_STATISTICS);
    importing::refresh_statistics(&mut transaction, analyze_at, &mut analyze_at)
        .await
        .unwrap();
    assert_eq!(analyze_at, importing::FIRST_STATISTICS * 2);
    // Both sides of the join now count this transaction's uncommitted rows.
    #[expect(clippy::cast_precision_loss, reason = "a small test row count")]
    let added = ROWS as f64 * 0.9;
    assert!(estimate(&mut transaction, "mash.messages").await >= before.0.max(0.0) + added);
    assert!(estimate(&mut transaction, "mash.message_payloads").await >= before.1.max(0.0) + added);
    for statement in [
        crate::history::turns::MESSAGES,
        crate::history::tool_activity::MESSAGES,
    ] {
        assert_keyed(&mut transaction, &source, statement).await;
    }
    transaction.rollback().await.unwrap();
    assert!(
        store
            .chat_messages(&source, "chat-7")
            .await
            .unwrap()
            .is_empty()
    );
    clean(&store, &source).await;
}
