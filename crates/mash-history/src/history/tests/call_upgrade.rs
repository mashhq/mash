//! The local-call link appends a nullable column without rewriting old events.
use super::super::*;
use super::scratch::Scratch;
use super::start_upgrade::{applied, ledger, urls, writer};

async fn earlier(scratch: &Scratch) -> PgPool {
    let pool = writer(scratch, 36).await;
    let migrations = sqlx::migrate::Migrator::with_migrations(
        MIGRATIONS
            .iter()
            .filter(|m| m.version <= 36)
            .cloned()
            .collect(),
    );
    migrate(&pool, &migrations).await.unwrap();
    sqlx::raw_sql(
        "INSERT INTO mash.machines(group_id,node_id,instance,record_owner)
        VALUES('upgrade','node','instance','owner');
        INSERT INTO mash.usage_events(group_id,node_id,occurred_at,operation,outcome,latency_ms)
        VALUES('upgrade','node',1000,'search','ok',5)",
    )
    .execute(&pool)
    .await
    .unwrap();
    pool
}

async fn columns(pool: &PgPool) -> Vec<String> {
    sqlx::query_scalar(
        "SELECT column_name::text FROM information_schema.columns
        WHERE table_schema='mash_analytics_v1' AND table_name='usage' ORDER BY ordinal_position",
    )
    .fetch_all(pool)
    .await
    .unwrap()
}

#[tokio::test]
#[ignore = "requires disposable PostgreSQL with CREATEDB"]
async fn postgres_history_call_upgrade_preserves_events_and_appends_view_column() {
    let (url, admin) = urls();
    Scratch::run("call_upgrade", &url, &admin, async |scratch| {
        let earlier = earlier(scratch).await;
        let mut expected = columns(&earlier).await;
        let before: serde_json::Value =
            sqlx::query_scalar("SELECT to_jsonb(u) FROM mash.usage_events u")
                .fetch_one(&earlier)
                .await
                .unwrap();
        let store = HistoryStore::open(&scratch.url).await.unwrap();
        assert_eq!(ledger(scratch).await, applied());
        expected.push("call_id".into());
        assert_eq!(columns(&store.pool).await, expected);
        let (after, call, client_event): (serde_json::Value, Option<String>, Option<String>) =
            sqlx::query_as("SELECT to_jsonb(u)-'call_id'-'client_event_id',call_id,client_event_id FROM mash.usage_events u")
                .fetch_one(&store.pool)
                .await
                .unwrap();
        assert_eq!(after, before);
        assert_eq!(call, None);
        assert_eq!(client_event, None);
        let secured: bool = sqlx::query_scalar(
            "SELECT reloptions @> ARRAY['security_barrier=true']
            FROM pg_class WHERE oid='mash_analytics_v1.usage'::regclass",
        )
        .fetch_one(&store.pool)
        .await
        .unwrap();
        assert!(secured);
        assert!(
            sqlx::query("UPDATE mash.machines SET instance=instance")
                .execute(&earlier)
                .await
                .is_err()
        );
        earlier.close().await;
        store.pool.close().await;
    })
    .await;
}

#[tokio::test]
#[ignore = "requires disposable PostgreSQL with CREATEDB"]
async fn postgres_history_interrupted_call_upgrade_is_atomic_and_retryable() {
    let (url, admin) = urls();
    Scratch::run("call_interrupted", &url, &admin, async |scratch| {
        let earlier = earlier(scratch).await;
        // Make the last statement fail, after the fence and column addition.
        sqlx::query("ALTER VIEW mash_analytics_v1.usage RENAME COLUMN latency_ms TO conflicting")
            .execute(&scratch.administrator)
            .await
            .unwrap();
        let before = scratch.snapshot().await;
        assert!(HistoryStore::open(&scratch.url).await.is_err());
        assert_eq!(scratch.snapshot().await, before);
        assert_eq!(ledger(scratch).await.last(), Some(&(36, true)));
        sqlx::query("UPDATE mash.machines SET instance=instance")
            .execute(&earlier)
            .await
            .unwrap();
        sqlx::query("ALTER VIEW mash_analytics_v1.usage RENAME COLUMN conflicting TO latency_ms")
            .execute(&scratch.administrator)
            .await
            .unwrap();
        let store = HistoryStore::open(&scratch.url).await.unwrap();
        assert_eq!(ledger(scratch).await, applied());
        earlier.close().await;
        store.pool.close().await;
    })
    .await;
}
