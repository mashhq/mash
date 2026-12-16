//! Schema 35 -> 36 adds the summary and chapter names Mashy writes on
//! request, atomically, and leaves all canonical history untouched.
use super::super::*;
use super::scratch::Scratch;
use super::start_upgrade::{applied, ledger, urls, writer};

async fn earlier(scratch: &Scratch) -> PgPool {
    let pool = writer(scratch, 35).await;
    let migrations = sqlx::migrate::Migrator::with_migrations(
        MIGRATIONS
            .iter()
            .filter(|migration| migration.version <= 35)
            .cloned()
            .collect(),
    );
    migrate(&pool, &migrations).await.unwrap();
    sqlx::raw_sql("INSERT INTO mash.machines(group_id,node_id,instance,record_owner) VALUES('upgrade','node','instance','owner');
        INSERT INTO mash.chats(group_id,node_id,id,provider) VALUES('upgrade','node','chat','codex')")
        .execute(&pool).await.unwrap();
    pool
}

#[tokio::test]
#[ignore = "requires disposable PostgreSQL with CREATEDB"]
async fn postgres_history_schema_36_adds_chapter_names_without_changing_history() {
    let (url, admin) = urls();
    Scratch::run("chapter_names_upgrade", &url, &admin, async |scratch| {
        let earlier = earlier(scratch).await;
        let before: serde_json::Value =
            sqlx::query_scalar("SELECT (to_jsonb(c)-'delivery')-'sessions_version'-'spans_version'-'programs_version' FROM mash.chats c")
                .fetch_one(&earlier)
                .await
                .unwrap();
        let store = HistoryStore::open(&scratch.url).await.unwrap();
        assert_eq!(ledger(scratch).await, applied());
        let after: serde_json::Value = sqlx::query_scalar(
            "SELECT (to_jsonb(c)-'delivery')-'references_version'-'sessions_version'-'spans_version'-'programs_version' FROM mash.chats c",
        )
        .fetch_one(&store.pool)
        .await
        .unwrap();
        assert_eq!(before, after);
        for table in ["mash.chapter_names", "mash.chapter_summaries"] {
            let granted: bool = sqlx::query_scalar(
                "SELECT has_table_privilege('mash_analytics_reader',$1,'SELECT')",
            )
            .bind(table)
            .fetch_one(&store.pool)
            .await
            .unwrap();
            assert!(!granted, "{table}");
        }
        assert!(
            sqlx::query("UPDATE mash.chats SET title=title")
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
async fn postgres_history_interrupted_schema_36_is_atomic_and_retryable() {
    let (url, admin) = urls();
    Scratch::run("chapter_names_interrupted", &url, &admin, async |scratch| {
        let earlier = earlier(scratch).await;
        // A table in the way fails the schema after its fence and first
        // table. None of those partial changes may survive.
        sqlx::query("CREATE TABLE mash.chapter_names (conflict integer)")
            .execute(&scratch.administrator)
            .await
            .unwrap();
        let before = scratch.snapshot().await;
        assert!(HistoryStore::open(&scratch.url).await.is_err());
        assert_eq!(scratch.snapshot().await, before);
        assert_eq!(ledger(scratch).await.last(), Some(&(35, true)));
        sqlx::query("UPDATE mash.chats SET title=title")
            .execute(&earlier)
            .await
            .unwrap();
        sqlx::query("DROP TABLE mash.chapter_names")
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
