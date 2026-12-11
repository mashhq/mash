//! Schema 26 upgrades a schema 25 database in place: no stored row changes,
//! the analytical views gain each message's content fingerprint, a period's
//! dialogue gets its index, and the previous release's writers are fenced. An
//! interrupted upgrade leaves schema 25 as it was. A ledger from a later build
//! is refused untouched (`origin_upgrade.rs`).
use super::super::*;
use super::scratch::Scratch;
use super::start_upgrade::{code, ledger, urls, writer};

/// A database at schema 25, as the previous release built it, holding one
/// chat and its prompt.
async fn schema_25(scratch: &Scratch) -> PgPool {
    let pool = writer(scratch, 25).await;
    let earlier = sqlx::migrate::Migrator::with_migrations(
        MIGRATIONS
            .iter()
            .filter(|migration| migration.version <= 25)
            .cloned()
            .collect(),
    );
    migrate(&pool, &earlier).await.unwrap();
    sqlx::raw_sql(
        "INSERT INTO mash.machines(group_id,node_id,instance,record_owner)
             VALUES('upgrade','node','instance','owner');
         INSERT INTO mash.chats(group_id,node_id,id,provider,title,display_title,created_at,updated_at)
             VALUES('upgrade','node','chat','codex','A chat'::bytea,'A chat',1000,2000);
         INSERT INTO mash.messages(group_id,node_id,id,chat_id,ordinal,role,context_parent,
                 created_at,content_fingerprint,dialogue_characters,has_dialogue,projection_present)
             VALUES('upgrade','node','prompt','chat',0,'user','',1000,'f0',5,true,true);
         INSERT INTO mash.message_payloads(group_id,node_id,id,content,projection)
             VALUES('upgrade','node','prompt','hello'::bytea,'hello'::bytea);
         INSERT INTO mash.message_analytics(group_id,node_id,id,chat_id,ordinal,role,created_at,
                 content_fingerprint,dialogue_characters,has_dialogue,projection_present,partition_key)
             VALUES('upgrade','node','prompt','chat',0,'user',1000,'f0',5,true,true,1000);",
    )
    .execute(&pool)
    .await
    .unwrap();
    pool
}

/// Every stored history row.
async fn history(scratch: &Scratch) -> serde_json::Value {
    sqlx::query_scalar(
        "SELECT jsonb_build_object(
             'chats',(SELECT jsonb_agg(to_jsonb(c) ORDER BY id) FROM mash.chats c),
             'messages',(SELECT jsonb_agg(to_jsonb(m) ORDER BY id) FROM mash.messages m),
             'analytics',(SELECT jsonb_agg(to_jsonb(a) ORDER BY id) FROM mash.message_analytics a),
             'payloads',(SELECT jsonb_agg(to_jsonb(p) ORDER BY id) FROM mash.message_payloads p))",
    )
    .fetch_one(&scratch.administrator)
    .await
    .unwrap()
}

async fn columns(scratch: &Scratch, view: &str) -> Vec<String> {
    sqlx::query_scalar(
        "SELECT attname::text FROM pg_attribute
         WHERE attrelid=$1::regclass AND attnum>0 AND NOT attisdropped ORDER BY attnum",
    )
    .bind(view)
    .fetch_all(&scratch.administrator)
    .await
    .unwrap()
}

#[tokio::test]
#[ignore = "requires disposable PostgreSQL with CREATEDB via MASH_TEST_POSTGRES_URL"]
async fn postgres_history_schema_26_upgrades_25_in_place_and_keeps_history() {
    let (url, admin) = urls();
    Scratch::run("mash_fingerprint_upgrade", &url, &admin, async |scratch| {
        let earlier = schema_25(scratch).await;
        let before = history(scratch).await;
        let views = [
            "mash.authorized_message_analytics",
            "mash_analytics_v1.message_analytics",
            "mash_analytics_v1.messages",
        ];
        let mut earlier_columns = Vec::new();
        for view in views {
            earlier_columns.push(columns(scratch, view).await);
        }
        assert_eq!(ledger(scratch).await, [(23, true), (24, true), (25, true)]);

        let store = HistoryStore::open(&scratch.url).await.unwrap();
        assert_eq!(
            ledger(scratch).await,
            [
                (23, true),
                (24, true),
                (25, true),
                (26, true),
                (27, true),
                (28, true),
                (29, true)
            ]
        );
        assert_eq!(history(scratch).await, before);
        // Each view keeps every earlier column in place and appends the fingerprint.
        for (view, earlier_columns) in views.into_iter().zip(earlier_columns) {
            let mut expected = earlier_columns;
            expected.push("content_fingerprint".into());
            assert_eq!(columns(scratch, view).await, expected, "{view}");
        }
        let index: String = sqlx::query_scalar(
            "SELECT indexdef FROM pg_indexes WHERE indexname='message_analytics_dialogue_time'",
        )
        .fetch_one(&scratch.administrator)
        .await
        .unwrap();
        assert!(index.contains("WHERE has_dialogue"), "{index}");

        // The previous release's writers are fenced; reading is not.
        let error = sqlx::query("UPDATE mash.chats SET title=title WHERE group_id='absent'")
            .execute(&earlier)
            .await
            .unwrap_err();
        assert_eq!(code(&error).as_deref(), Some("MSH01"));
        let count: i64 = sqlx::query_scalar("SELECT count(*) FROM mash.message_analytics")
            .fetch_one(&earlier)
            .await
            .unwrap();
        assert_eq!(count, 1);
        earlier.close().await;
        store.pool.close().await;
    })
    .await;
}

#[tokio::test]
#[ignore = "requires disposable PostgreSQL with CREATEDB via MASH_TEST_POSTGRES_URL"]
async fn postgres_history_interrupted_schema_26_upgrade_leaves_schema_25_unchanged() {
    let (url, admin) = urls();
    Scratch::run(
        "mash_fingerprint_interrupted",
        &url,
        &admin,
        async |scratch| {
            let earlier = schema_25(scratch).await;
            // The upgrade's index fails after it replaced the writer guard.
            sqlx::query("CREATE INDEX message_analytics_dialogue_time ON mash.chats (id)")
                .execute(&scratch.administrator)
                .await
                .unwrap();
            let before = scratch.snapshot().await;
            let rows = history(scratch).await;
            let error = HistoryStore::open(&scratch.url).await.err().unwrap();
            assert_eq!(error.error.kind, crate::ErrorKind::SchemaIncompatible);
            assert_eq!(scratch.snapshot().await, before);
            assert_eq!(history(scratch).await, rows);
            assert_eq!(ledger(scratch).await, [(23, true), (24, true), (25, true)]);
            // Schema 25's writers still write, so nothing was half applied.
            sqlx::query("UPDATE mash.chats SET title=title WHERE group_id='upgrade'")
                .execute(&earlier)
                .await
                .unwrap();
            earlier.close().await;

            sqlx::query("DROP INDEX mash.message_analytics_dialogue_time")
                .execute(&scratch.administrator)
                .await
                .unwrap();
            let store = HistoryStore::open(&scratch.url).await.unwrap();
            assert_eq!(
                ledger(scratch).await,
                [
                    (23, true),
                    (24, true),
                    (25, true),
                    (26, true),
                    (27, true),
                    (28, true),
                    (29, true)
                ]
            );
            assert_eq!(history(scratch).await, rows);
            store.pool.close().await;
        },
    )
    .await;
}
