//! Schema 43 -> 44 adds annotations and their runs, atomically, grants the
//! analytical reader only their scoped views, and leaves history untouched.
use super::super::*;
use super::scratch::Scratch;
use super::start_upgrade::{applied, ledger, urls, writer};

async fn earlier(scratch: &Scratch) -> PgPool {
    let pool = writer(scratch, 43).await;
    let migrations = sqlx::migrate::Migrator::with_migrations(
        MIGRATIONS
            .iter()
            .filter(|migration| migration.version <= 43)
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
async fn postgres_history_schema_44_adds_annotations_without_changing_history() {
    let (url, admin) = urls();
    Scratch::run("annotations_upgrade", &url, &admin, async |scratch| {
        let earlier = earlier(scratch).await;
        let before: serde_json::Value = sqlx::query_scalar("SELECT to_jsonb(c)-'references_version'-'sessions_version'-'spans_version'-'programs_version' FROM mash.chats c")
            .fetch_one(&earlier)
            .await
            .unwrap();
        let store = HistoryStore::open(&scratch.url).await.unwrap();
        assert_eq!(ledger(scratch).await, applied());
        let after: serde_json::Value = sqlx::query_scalar("SELECT to_jsonb(c)-'references_version'-'sessions_version'-'spans_version'-'programs_version' FROM mash.chats c")
            .fetch_one(&store.pool)
            .await
            .unwrap();
        assert_eq!(before, after);
        for (relation, granted) in [
            ("mash.annotation_runs", false),
            ("mash.chat_annotations", false),
            ("mash.chat_annotation_facts", false),
            ("mash_analytics_v1.annotations", true),
            ("mash_analytics_v1.annotation_facts", true),
            ("mash_analytics_v1.annotation_runs", true),
        ] {
            let reads: bool = sqlx::query_scalar(
                "SELECT has_table_privilege('mash_analytics_reader',$1,'SELECT')",
            )
            .bind(relation)
            .fetch_one(&store.pool)
            .await
            .unwrap();
            assert_eq!(reads, granted, "{relation}");
        }
        for view in ["annotations", "annotation_facts", "annotation_runs"] {
            let options: Vec<String> = sqlx::query_scalar(
                "SELECT unnest(reloptions) FROM pg_class c JOIN pg_namespace n ON n.oid=c.relnamespace
                 WHERE n.nspname='mash_analytics_v1' AND c.relname=$1",
            )
            .bind(view)
            .fetch_all(&store.pool)
            .await
            .unwrap();
            assert!(options.iter().any(|option| option == "security_barrier=true"), "{view}");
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
async fn postgres_history_interrupted_schema_44_is_atomic_and_retryable() {
    let (url, admin) = urls();
    Scratch::run("annotations_interrupted", &url, &admin, async |scratch| {
        let earlier = earlier(scratch).await;
        // A table in the way fails the schema after its fence and first
        // table. None of those partial changes may survive.
        sqlx::query("CREATE TABLE mash.chat_annotations (conflict integer)")
            .execute(&scratch.administrator)
            .await
            .unwrap();
        let before = scratch.snapshot().await;
        assert!(HistoryStore::open(&scratch.url).await.is_err());
        assert_eq!(scratch.snapshot().await, before);
        assert_eq!(ledger(scratch).await.last(), Some(&(43, true)));
        sqlx::query("UPDATE mash.chats SET title=title")
            .execute(&earlier)
            .await
            .unwrap();
        sqlx::query("DROP TABLE mash.chat_annotations")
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
