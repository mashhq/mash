//! Schema 47 -> 48 records how much of its agent's history each scan reads,
//! atomically, counting every scan recorded before as a scan of everything.
use super::super::*;
use super::scratch::Scratch;
use super::start_upgrade::{applied, code, ledger, urls, writer};

async fn earlier(scratch: &Scratch) -> PgPool {
    let pool = writer(scratch, 47).await;
    let migrations = sqlx::migrate::Migrator::with_migrations(
        MIGRATIONS
            .iter()
            .filter(|migration| migration.version <= 47)
            .cloned()
            .collect(),
    );
    migrate(&pool, &migrations).await.unwrap();
    sqlx::raw_sql("INSERT INTO mash.machines(group_id,node_id,instance,record_owner) VALUES('upgrade','node','instance','owner');
        INSERT INTO mash.ingestion_scans(group_id,node_id,id,provider,interpretation_version,authoritative,complete,start_sequence) VALUES('upgrade','node','scan','codex',1,true,false,1)")
        .execute(&pool).await.unwrap();
    pool
}

#[tokio::test]
#[ignore = "requires disposable PostgreSQL with CREATEDB"]
async fn postgres_history_schema_48_counts_earlier_scans_as_scans_of_everything() {
    let (url, admin) = urls();
    Scratch::run("scan_selection_upgrade", &url, &admin, async |scratch| {
        let earlier = earlier(scratch).await;
        let store = HistoryStore::open(&scratch.url).await.unwrap();
        assert_eq!(ledger(scratch).await, applied());
        let selection: String =
            sqlx::query_scalar("SELECT selection FROM mash.ingestion_scans WHERE id='scan'")
                .fetch_one(&store.pool)
                .await
                .unwrap();
        assert_eq!(selection, "everything");
        let refused = sqlx::query("UPDATE mash.ingestion_scans SET selection='some'")
            .execute(&store.pool)
            .await
            .unwrap_err();
        assert_eq!(code(&refused).as_deref(), Some("23514"));
        let indexed: bool = sqlx::query_scalar(
            "SELECT EXISTS(SELECT 1 FROM pg_indexes WHERE schemaname='mash' AND indexname='ingestion_scans_by_start')",
        )
        .fetch_one(&store.pool)
        .await
        .unwrap();
        assert!(indexed);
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
async fn postgres_history_interrupted_schema_48_is_atomic_and_retryable() {
    let (url, admin) = urls();
    Scratch::run(
        "scan_selection_interrupted",
        &url,
        &admin,
        async |scratch| {
            let earlier = earlier(scratch).await;
            // An index in the way fails the schema after its column. Neither
            // may survive.
            sqlx::query("CREATE INDEX ingestion_scans_by_start ON mash.ingestion_scans(id)")
                .execute(&scratch.administrator)
                .await
                .unwrap();
            let before = scratch.snapshot().await;
            assert!(HistoryStore::open(&scratch.url).await.is_err());
            assert_eq!(scratch.snapshot().await, before);
            assert_eq!(ledger(scratch).await.last(), Some(&(47, true)));
            sqlx::query("UPDATE mash.machines SET revision=revision+1")
                .execute(&earlier)
                .await
                .unwrap();
            sqlx::query("DROP INDEX mash.ingestion_scans_by_start")
                .execute(&scratch.administrator)
                .await
                .unwrap();
            let store = HistoryStore::open(&scratch.url).await.unwrap();
            assert_eq!(ledger(scratch).await, applied());
            earlier.close().await;
            store.pool.close().await;
        },
    )
    .await;
}
