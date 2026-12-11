//! Schema 27 upgrades a schema 26 database in place: no stored history row
//! changes, the usage log's table and analytical views appear, and the
//! previous release's writers are fenced. An interrupted upgrade leaves
//! schema 26 as it was.
use super::super::*;
use super::scratch::Scratch;
use super::start_upgrade::{code, ledger, urls, writer};

/// A database at schema 26, as the previous release built it, holding one
/// chat and its prompt.
async fn schema_26(scratch: &Scratch) -> PgPool {
    let pool = writer(scratch, 26).await;
    let earlier = sqlx::migrate::Migrator::with_migrations(
        MIGRATIONS
            .iter()
            .filter(|migration| migration.version <= 26)
            .cloned()
            .collect(),
    );
    migrate(&pool, &earlier).await.unwrap();
    sqlx::raw_sql(
        "INSERT INTO mash.machines(group_id,node_id,instance,record_owner)
             VALUES('upgrade','node','instance','owner');
         INSERT INTO mash.chats(group_id,node_id,id,provider,title,display_title,created_at,updated_at)
             VALUES('upgrade','node','chat','codex','A chat'::bytea,'A chat',1000,2000);",
    )
    .execute(&pool)
    .await
    .unwrap();
    pool
}

async fn chats(scratch: &Scratch) -> serde_json::Value {
    sqlx::query_scalar("SELECT jsonb_agg(to_jsonb(c) ORDER BY id) FROM mash.chats c")
        .fetch_one(&scratch.administrator)
        .await
        .unwrap()
}

#[tokio::test]
#[ignore = "requires disposable PostgreSQL with CREATEDB via MASH_TEST_POSTGRES_URL"]
async fn postgres_history_schema_27_adds_the_usage_log_and_keeps_history() {
    let (url, admin) = urls();
    Scratch::run("mash_usage_upgrade", &url, &admin, async |scratch| {
        let earlier = schema_26(scratch).await;
        let before = chats(scratch).await;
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
        assert_eq!(chats(scratch).await, before);
        // The restricted reader sees the views and not the table.
        let granted: Vec<(String, bool)> = sqlx::query_as(
            "SELECT relation, has_table_privilege('mash_analytics_reader', relation, 'SELECT')
             FROM unnest(ARRAY['mash_analytics_v1.usage','mash_analytics_v1.usage_results',
                               'mash.usage_events']) relation",
        )
        .fetch_all(&scratch.administrator)
        .await
        .unwrap();
        assert_eq!(
            granted,
            [
                ("mash_analytics_v1.usage".into(), true),
                ("mash_analytics_v1.usage_results".into(), true),
                ("mash.usage_events".into(), false),
            ]
        );
        // The previous release's writers are fenced; reading is not.
        let error = sqlx::query("UPDATE mash.chats SET title=title WHERE group_id='absent'")
            .execute(&earlier)
            .await
            .unwrap_err();
        assert_eq!(code(&error).as_deref(), Some("MSH01"));
        earlier.close().await;
        store.pool.close().await;
    })
    .await;
}

#[tokio::test]
#[ignore = "requires disposable PostgreSQL with CREATEDB via MASH_TEST_POSTGRES_URL"]
async fn postgres_history_interrupted_schema_27_upgrade_leaves_schema_26_unchanged() {
    let (url, admin) = urls();
    Scratch::run("mash_usage_interrupted", &url, &admin, async |scratch| {
        let earlier = schema_26(scratch).await;
        // The upgrade's view fails after it replaced the writer guard.
        sqlx::query("CREATE VIEW mash_analytics_v1.usage_results AS SELECT 1 AS one")
            .execute(&scratch.administrator)
            .await
            .unwrap();
        let before = scratch.snapshot().await;
        let error = HistoryStore::open(&scratch.url).await.err().unwrap();
        assert_eq!(error.error.kind, crate::ErrorKind::SchemaIncompatible);
        assert_eq!(scratch.snapshot().await, before);
        assert_eq!(
            ledger(scratch).await,
            [(23, true), (24, true), (25, true), (26, true)]
        );
        // Schema 26's writers still write, so nothing was half applied.
        sqlx::query("UPDATE mash.chats SET title=title WHERE group_id='upgrade'")
            .execute(&earlier)
            .await
            .unwrap();
        earlier.close().await;
        sqlx::query("DROP VIEW mash_analytics_v1.usage_results")
            .execute(&scratch.administrator)
            .await
            .unwrap();
        let store = HistoryStore::open(&scratch.url).await.unwrap();
        assert_eq!(ledger(scratch).await.len(), MIGRATIONS.iter().count());
        store.pool.close().await;
    })
    .await;
}
