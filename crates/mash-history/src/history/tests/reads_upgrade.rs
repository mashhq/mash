//! Schema 30 upgrades the previous schema in place: no stored row changes,
//! the read-signal views appear for the restricted reader, the usage log's
//! table stays closed to it, and the previous release's writers are fenced.
//! An interrupted upgrade leaves the previous schema as it was.
use super::super::*;
use super::scratch::Scratch;
use super::start_upgrade::{applied, code, ledger, urls, writer};

/// The schema before 30, whichever this build holds.
fn previous() -> i64 {
    MIGRATIONS
        .iter()
        .map(|migration| migration.version)
        .filter(|version| *version < 30)
        .max()
        .unwrap()
}

/// A database at the previous schema holding a record and a read of it.
async fn earlier_schema(scratch: &Scratch) -> PgPool {
    let version = previous();
    let pool = writer(scratch, version).await;
    let earlier = sqlx::migrate::Migrator::with_migrations(
        MIGRATIONS
            .iter()
            .filter(|migration| migration.version <= version)
            .cloned()
            .collect(),
    );
    migrate(&pool, &earlier).await.unwrap();
    sqlx::raw_sql(
        "INSERT INTO mash.machines(group_id,node_id,instance,record_owner)
             VALUES('upgrade','node','instance','owner');
         INSERT INTO mash.records(group_id,node_id,id,owner,kind,scope,display_scope,revision)
             VALUES('upgrade','node','record','owner','note','{\"kind\":\"personal\"}','{\"kind\":\"personal\"}',1);
         INSERT INTO mash.record_revisions(group_id,node_id,record_id,revision,body,display_body,recorded_at,statement_lower)
             VALUES('upgrade','node','record',1,'{}','{\"details\":{\"state\":\"active\"}}',1000,'record'::bytea);
         INSERT INTO mash.usage_events(group_id,node_id,occurred_at,operation,caller,outcome,result_count,results,latency_ms)
             VALUES('upgrade','node',2000,'recall_records','mcp','ok',1,'[{\"node\":\"node\",\"record\":\"record\",\"rank\":0}]',1),
                   ('upgrade','node',3000,'recall_records','hook','ok',0,'[]',1);",
    )
    .execute(&pool)
    .await
    .unwrap();
    pool
}

/// Every stored row the views read.
async fn stored(scratch: &Scratch) -> serde_json::Value {
    sqlx::query_scalar(
        "SELECT jsonb_build_object(
             'records',(SELECT jsonb_agg(to_jsonb(r) ORDER BY id) FROM mash.records r),
             'revisions',(SELECT jsonb_agg(to_jsonb(v)-'moved_from' ORDER BY record_id,revision) FROM mash.record_revisions v),
             'usage',(SELECT jsonb_agg(to_jsonb(u)-'call_id'-'client_event_id' ORDER BY id)
                      FROM mash.usage_events u))",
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
async fn postgres_history_schema_30_adds_the_read_signal_views_and_keeps_every_row() {
    let (url, admin) = urls();
    Scratch::run("mash_reads_upgrade", &url, &admin, async |scratch| {
        let earlier = earlier_schema(scratch).await;
        let before = stored(scratch).await;
        let usage = columns(scratch, "mash_analytics_v1.usage").await;
        let records = columns(scratch, "mash_analytics_v1.memory_records").await;

        let store = HistoryStore::open(&scratch.url).await.unwrap();
        assert_eq!(ledger(scratch).await, applied());
        assert!(ledger(scratch).await.contains(&(30, true)));
        assert_eq!(stored(scratch).await, before);
        // Schema 37 appends the optional call ID; every earlier column stays in place.
        let mut linked_usage = usage;
        linked_usage.push("call_id".into());
        assert_eq!(
            columns(scratch, "mash_analytics_v1.usage").await,
            linked_usage
        );
        let linked: i64 = sqlx::query_scalar(
            "SELECT count(*) FROM mash.usage_events
             WHERE call_id IS NOT NULL OR client_event_id IS NOT NULL",
        )
        .fetch_one(&scratch.administrator)
        .await
        .unwrap();
        assert_eq!(linked, 0);
        // Schema 31 appends how a record reads once its reviews apply.
        let mut reviewed = records;
        reviewed.extend(
            [
                "review_action",
                "reviewed_at",
                "effective_state",
                "effective_review",
            ]
            .map(str::to_owned),
        );
        // Later schemas may append after them; earlier ones stay in place.
        let now = columns(scratch, "mash_analytics_v1.memory_records").await;
        assert_eq!(now[..reviewed.len().min(now.len())], reviewed[..]);
        // The restricted reader sees the new views and still not the table.
        let granted: Vec<(String, bool)> = sqlx::query_as(
            "SELECT relation, has_table_privilege('mash_analytics_reader', relation, 'SELECT')
             FROM unnest(ARRAY['mash_analytics_v1.memory_reads','mash_analytics_v1.memory_misses',
                               'mash.usage_events']) relation",
        )
        .fetch_all(&scratch.administrator)
        .await
        .unwrap();
        assert_eq!(
            granted,
            [
                ("mash_analytics_v1.memory_reads".into(), true),
                ("mash_analytics_v1.memory_misses".into(), true),
                ("mash.usage_events".into(), false),
            ]
        );
        for view in ["memory_reads", "memory_misses"] {
            let names = columns(scratch, &format!("mash_analytics_v1.{view}")).await;
            assert!(!names.iter().any(|name| name == "query"), "{names:?}");
            let barrier: bool = sqlx::query_scalar(
                "SELECT COALESCE(reloptions @> ARRAY['security_barrier=true'],false)
                 FROM pg_class WHERE oid=$1::regclass",
            )
            .bind(format!("mash_analytics_v1.{view}"))
            .fetch_one(&scratch.administrator)
            .await
            .unwrap();
            assert!(barrier, "{view}");
        }

        // The previous release's writers are fenced; reading is not.
        let error = sqlx::query("UPDATE mash.machines SET revision=revision+1")
            .execute(&earlier)
            .await
            .unwrap_err();
        assert_eq!(code(&error).as_deref(), Some("MSH01"));
        let count: i64 = sqlx::query_scalar("SELECT count(*) FROM mash.usage_events")
            .fetch_one(&earlier)
            .await
            .unwrap();
        assert_eq!(count, 2);
        earlier.close().await;
        store.pool.close().await;
    })
    .await;
}

#[tokio::test]
#[ignore = "requires disposable PostgreSQL with CREATEDB via MASH_TEST_POSTGRES_URL"]
async fn postgres_history_interrupted_schema_30_upgrade_leaves_the_previous_schema_unchanged() {
    let (url, admin) = urls();
    Scratch::run("mash_reads_interrupted", &url, &admin, async |scratch| {
        let earlier = earlier_schema(scratch).await;
        // The upgrade's second view fails after it replaced the writer guard
        // and created the first.
        sqlx::query("CREATE VIEW mash_analytics_v1.memory_misses AS SELECT 1 AS taken")
            .execute(&scratch.administrator)
            .await
            .unwrap();
        let before = scratch.snapshot().await;
        let rows = stored(scratch).await;
        let ledger_before = ledger(scratch).await;
        let error = HistoryStore::open(&scratch.url).await.err().unwrap();
        assert_eq!(error.error.kind, crate::ErrorKind::SchemaIncompatible);
        assert_eq!(scratch.snapshot().await, before);
        assert_eq!(stored(scratch).await, rows);
        assert_eq!(ledger(scratch).await, ledger_before);
        // The previous schema's writers still write, so nothing was half applied.
        sqlx::query("UPDATE mash.machines SET revision=revision+1")
            .execute(&earlier)
            .await
            .unwrap();
        earlier.close().await;

        sqlx::query("DROP VIEW mash_analytics_v1.memory_misses")
            .execute(&scratch.administrator)
            .await
            .unwrap();
        let store = HistoryStore::open(&scratch.url).await.unwrap();
        assert_eq!(ledger(scratch).await, applied());
        store.pool.close().await;
    })
    .await;
}
