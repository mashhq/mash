//! Schema 46 -> 47 moves each machine's record revision to a row of its own,
//! atomically, keeps the analytical sources view's column, gives every new
//! machine the row, and leaves history untouched.
use super::super::*;
use super::scratch::Scratch;
use super::start_upgrade::{applied, code, ledger, urls, writer};

async fn earlier(scratch: &Scratch) -> PgPool {
    let pool = writer(scratch, 46).await;
    let migrations = sqlx::migrate::Migrator::with_migrations(
        MIGRATIONS
            .iter()
            .filter(|migration| migration.version <= 46)
            .cloned()
            .collect(),
    );
    migrate(&pool, &migrations).await.unwrap();
    sqlx::raw_sql("INSERT INTO mash.machines(group_id,node_id,instance,record_owner,record_revision) VALUES('upgrade','node','instance','owner',7),('upgrade','other','instance2','owner2',0);
        INSERT INTO mash.chats(group_id,node_id,id,provider) VALUES('upgrade','node','chat','codex')")
        .execute(&pool).await.unwrap();
    pool
}

#[tokio::test]
#[ignore = "requires disposable PostgreSQL with CREATEDB"]
async fn postgres_history_schema_47_moves_the_record_revision_to_its_own_row() {
    let (url, admin) = urls();
    Scratch::run("record_state_upgrade", &url, &admin, async |scratch| {
        let earlier = earlier(scratch).await;
        let chats = "SELECT to_jsonb(c)-'references_version' FROM mash.chats c";
        let before: serde_json::Value = sqlx::query_scalar(chats)
            .fetch_one(&earlier)
            .await
            .unwrap();
        let store = HistoryStore::open(&scratch.url).await.unwrap();
        assert_eq!(ledger(scratch).await, applied());
        let after: serde_json::Value = sqlx::query_scalar(chats)
            .fetch_one(&store.pool)
            .await
            .unwrap();
        assert_eq!(before, after);
        let moved: Vec<(String, i64)> = sqlx::query_as(
            "SELECT node_id,revision FROM mash.record_state WHERE group_id='upgrade' ORDER BY node_id",
        )
        .fetch_all(&store.pool)
        .await
        .unwrap();
        assert_eq!(moved, [("node".to_owned(), 7), ("other".to_owned(), 0)]);
        let column: bool = sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM information_schema.columns WHERE table_schema='mash' AND table_name='machines' AND column_name='record_revision')")
            .fetch_one(&store.pool).await.unwrap();
        assert!(!column, "the machine row keeps no record revision");
        // The analytical view keeps its column, read from the new row; the
        // reader is granted the view and not the table.
        let definition: String =
            sqlx::query_scalar("SELECT pg_get_viewdef('mash_analytics_v1.sources'::regclass)")
                .fetch_one(&store.pool)
                .await
                .unwrap();
        assert!(definition.contains("record_state"), "{definition}");
        for (relation, granted) in [
            ("mash.record_state", false),
            ("mash_analytics_v1.sources", true),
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
        // A machine admitted now, or admitted again after retirement, has its
        // row from the start.
        let identity = crate::history::node_identity("upgrade", "new");
        store.admit(&identity).await.unwrap();
        store
            .retire(&crate::history::node_identity("upgrade", "node"))
            .await
            .unwrap();
        let rows: Vec<(String, i64)> = sqlx::query_as(
            "SELECT node_id,revision FROM mash.record_state WHERE group_id='upgrade' ORDER BY node_id",
        )
        .fetch_all(&store.pool)
        .await
        .unwrap();
        assert_eq!(
            rows,
            [
                ("new".to_owned(), 0),
                ("node".to_owned(), 0),
                ("other".to_owned(), 0)
            ]
        );
        // The previous release's writers are fenced.
        let error = sqlx::query("UPDATE mash.machines SET revision=revision+1")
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
#[ignore = "requires disposable PostgreSQL with CREATEDB"]
async fn postgres_history_interrupted_schema_47_is_atomic_and_retryable() {
    let (url, admin) = urls();
    Scratch::run("record_state_interrupted", &url, &admin, async |scratch| {
        let earlier = earlier(scratch).await;
        // A table in the way fails the schema after its fence. None of its
        // changes may survive, the machine's record revision included.
        sqlx::query("CREATE TABLE mash.record_state (conflict integer)")
            .execute(&scratch.administrator)
            .await
            .unwrap();
        let before = scratch.snapshot().await;
        assert!(HistoryStore::open(&scratch.url).await.is_err());
        assert_eq!(scratch.snapshot().await, before);
        assert_eq!(ledger(scratch).await.last(), Some(&(46, true)));
        let kept: i64 =
            sqlx::query_scalar("SELECT record_revision FROM mash.machines WHERE node_id='node'")
                .fetch_one(&earlier)
                .await
                .unwrap();
        assert_eq!(kept, 7);
        sqlx::query("DROP TABLE mash.record_state")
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
