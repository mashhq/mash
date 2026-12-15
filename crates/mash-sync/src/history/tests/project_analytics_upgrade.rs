//! Schema 34 -> 35 is atomic and leaves all canonical history untouched.
use super::super::*;
use super::scratch::Scratch;
use super::start_upgrade::{applied, ledger, urls, writer};

async fn earlier(scratch: &Scratch) -> PgPool {
    let pool = writer(scratch, 34).await;
    let migrations = sqlx::migrate::Migrator::with_migrations(
        MIGRATIONS
            .iter()
            .filter(|migration| migration.version <= 34)
            .cloned()
            .collect(),
    );
    migrate(&pool, &migrations).await.unwrap();
    sqlx::raw_sql("INSERT INTO mash.machines(group_id,node_id,instance,record_owner) VALUES('upgrade','node','instance','owner');
        INSERT INTO mash.chats(group_id,node_id,id,provider,project,repository,main_project) VALUES('upgrade','node','chat','codex','/tree','git@github.com:Owner/Repo.git','/main')")
        .execute(&pool).await.unwrap();
    pool
}

#[tokio::test]
#[ignore = "requires disposable PostgreSQL with CREATEDB"]
async fn postgres_history_schema_35_backfills_projects_without_changing_history() {
    let (url, admin) = urls();
    Scratch::run("project_analytics_upgrade", &url, &admin, async |scratch| {
        let earlier = earlier(scratch).await;
        let before: serde_json::Value =
            sqlx::query_scalar("SELECT (to_jsonb(c)-'delivery')-'sessions_version'-'spans_version'-'programs_version' FROM mash.chats c")
                .fetch_one(&earlier)
                .await
                .unwrap();
        let store = HistoryStore::open(&scratch.url).await.unwrap();
        store.detect_renames().await.unwrap();
        assert_eq!(ledger(scratch).await, applied());
        let after: serde_json::Value = sqlx::query_scalar(
            "SELECT (to_jsonb(c)-'delivery')-'references_version'-'sessions_version'-'spans_version'-'programs_version' FROM mash.chats c",
        )
        .fetch_one(&store.pool)
        .await
        .unwrap();
        assert_eq!(before, after);
        let key: String = sqlx::query_scalar(
            "SELECT project_key FROM mash.project_lookup WHERE kind='repository'",
        )
        .fetch_one(&store.pool)
        .await
        .unwrap();
        assert_eq!(key, "github.com/owner/repo");
        let granted: bool = sqlx::query_scalar(
            "SELECT has_table_privilege('mash_analytics_reader','mash.project_lookup','SELECT')",
        )
        .fetch_one(&store.pool)
        .await
        .unwrap();
        assert!(!granted);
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
async fn postgres_history_interrupted_schema_35_is_atomic_and_retryable() {
    let (url, admin) = urls();
    Scratch::run("project_analytics_interrupted", &url, &admin, async |scratch| {
        let earlier = earlier(scratch).await;
        // A conflicting final view column fails after the table and earlier
        // view replacements. None of those partial changes may survive.
        // Use the last view's actual definition, preserving its old columns.
        let definition: String = sqlx::query_scalar("SELECT pg_get_viewdef('mash_analytics_v1.messages'::regclass)").fetch_one(&scratch.administrator).await.unwrap();
        let conflict = format!("CREATE OR REPLACE VIEW mash_analytics_v1.messages WITH (security_barrier=true) AS SELECT old.*, 0::integer AS context_parent FROM ({}) old", definition.trim_end_matches([';', '\n']));
        sqlx::raw_sql(sqlx::AssertSqlSafe(conflict)).execute(&scratch.administrator).await.unwrap();
        let before = scratch.snapshot().await;
        assert!(HistoryStore::open(&scratch.url).await.is_err());
        assert_eq!(scratch.snapshot().await, before);
        assert_eq!(ledger(scratch).await.last(), Some(&(34, true)));
        sqlx::query("UPDATE mash.chats SET title=title").execute(&earlier).await.unwrap();
        // Dropping only the conflicting view is safe in this disposable
        // database; recreate the exact released definition for the retry.
        sqlx::query("DROP VIEW mash_analytics_v1.messages").execute(&scratch.administrator).await.unwrap();
        sqlx::raw_sql(sqlx::AssertSqlSafe(format!("CREATE VIEW mash_analytics_v1.messages WITH (security_barrier=true) AS {definition}"))).execute(&scratch.administrator).await.unwrap();
        sqlx::query("GRANT SELECT ON mash_analytics_v1.messages TO mash_analytics_reader").execute(&scratch.administrator).await.unwrap();
        let store = HistoryStore::open(&scratch.url).await.unwrap();
        assert_eq!(ledger(scratch).await, applied());
        store.detect_renames().await.unwrap();
        earlier.close().await;
        store.pool.close().await;
    }).await;
}
