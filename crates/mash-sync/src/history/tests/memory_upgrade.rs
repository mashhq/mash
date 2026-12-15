//! Schema 28 upgrades the previous schema in place: no stored row changes,
//! links gain a null `linked_at`, the memory views appear, `memories` gains
//! its appended columns, and the previous release's writers are fenced. An
//! interrupted upgrade leaves the previous schema as it was.
use super::super::*;
use super::scratch::Scratch;
use super::start_upgrade::{code, ledger, urls, writer};

/// The schema before 28, whichever this build holds.
fn previous() -> i64 {
    MIGRATIONS
        .iter()
        .map(|migration| migration.version)
        .filter(|version| *version < 28)
        .max()
        .unwrap()
}

/// A database at the previous schema holding a chat and two records, one
/// superseding the other, with a link of each kind its writers made.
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
         INSERT INTO mash.chats(group_id,node_id,id,provider,title,display_title,created_at,updated_at)
             VALUES('upgrade','node','chat','codex','A chat'::bytea,'A chat',1000,2000);
         INSERT INTO mash.records(group_id,node_id,id,owner,kind,scope,display_scope,revision)
             VALUES('upgrade','node','old','owner','note','{\"kind\":\"personal\"}','{\"kind\":\"personal\"}',2),
                   ('upgrade','node','new','owner','note','{\"kind\":\"personal\"}','{\"kind\":\"personal\"}',1);
         INSERT INTO mash.record_revisions(group_id,node_id,record_id,revision,body,display_body,recorded_at,statement_lower)
             VALUES('upgrade','node','old',1,'{}','{\"details\":{\"state\":\"active\"}}',1000,'old'::bytea),
                   ('upgrade','node','old',2,'{}','{\"details\":{\"state\":\"superseded\"}}',2000,'old'::bytea),
                   ('upgrade','node','new',1,'{}','{\"details\":{\"state\":\"active\"}}',2000,'new'::bytea);
         INSERT INTO mash.record_links(group_id,node_id,source_id,target_id,relation)
             VALUES('upgrade','node','new','old','supersedes');",
    )
    .execute(&pool)
    .await
    .unwrap();
    pool
}

/// Every stored record row, without the columns schema 28 and later add.
async fn records(scratch: &Scratch) -> serde_json::Value {
    sqlx::query_scalar(
        "SELECT jsonb_build_object(
             'records',(SELECT jsonb_agg(to_jsonb(r) ORDER BY id) FROM mash.records r),
             'revisions',(SELECT jsonb_agg(to_jsonb(v)-'search_text'-'moved_from' ORDER BY record_id,revision) FROM mash.record_revisions v),
             'links',(SELECT jsonb_agg(to_jsonb(l)-'linked_at' ORDER BY source_id) FROM mash.record_links l),
             'chats',(SELECT jsonb_agg((to_jsonb(c)-'delivery')-'main_project'-'references_version'-'sessions_version'-'spans_version'-'programs_version' ORDER BY id) FROM mash.chats c))",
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
async fn postgres_history_schema_28_upgrades_the_previous_schema_in_place_and_keeps_records() {
    let (url, admin) = urls();
    Scratch::run("mash_memory_upgrade", &url, &admin, async |scratch| {
        let earlier = earlier_schema(scratch).await;
        let before = records(scratch).await;
        let memories = columns(scratch, "mash_analytics_v1.memories").await;
        let evidence = columns(scratch, "mash_analytics_v1.evidence").await;

        let store = HistoryStore::open(&scratch.url).await.unwrap();
        assert_eq!(
            ledger(scratch).await.last(),
            Some(&(schema_version(), true))
        );
        assert_eq!(records(scratch).await, before);
        let linked: Vec<Option<i64>> =
            sqlx::query_scalar("SELECT linked_at FROM mash.record_links")
                .fetch_all(&scratch.administrator)
                .await
                .unwrap();
        assert_eq!(linked, [None]);
        // The released views keep every column in place; `memories` appends.
        let mut appended = memories;
        appended.extend(["agent", "machine", "state", "review"].map(String::from));
        assert_eq!(
            columns(scratch, "mash_analytics_v1.memories").await,
            appended
        );
        assert_eq!(
            columns(scratch, "mash_analytics_v1.evidence").await,
            evidence
        );
        for view in ["memory_records", "memory_events", "memory_links"] {
            let readable: bool = sqlx::query_scalar(
                "SELECT has_table_privilege('mash_analytics_reader',$1,'SELECT')",
            )
            .bind(format!("mash_analytics_v1.{view}"))
            .fetch_one(&scratch.administrator)
            .await
            .unwrap();
            assert!(readable, "{view}");
        }

        // The previous release's writers are fenced; reading is not.
        let error = sqlx::query("UPDATE mash.machines SET record_revision=record_revision+1")
            .execute(&earlier)
            .await
            .unwrap_err();
        assert_eq!(code(&error).as_deref(), Some("MSH01"));
        let count: i64 = sqlx::query_scalar("SELECT count(*) FROM mash.record_links")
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
async fn postgres_history_interrupted_schema_28_upgrade_leaves_the_previous_schema_unchanged() {
    let (url, admin) = urls();
    Scratch::run("mash_memory_interrupted", &url, &admin, async |scratch| {
        let earlier = earlier_schema(scratch).await;
        // The upgrade's links view fails after it replaced the writer guard
        // and added the column.
        sqlx::query("CREATE VIEW mash_analytics_v1.memory_links AS SELECT 1 AS taken")
            .execute(&scratch.administrator)
            .await
            .unwrap();
        let before = scratch.snapshot().await;
        let rows = records(scratch).await;
        let ledger_before = ledger(scratch).await;
        let error = HistoryStore::open(&scratch.url).await.err().unwrap();
        assert_eq!(error.error.kind, crate::ErrorKind::SchemaIncompatible);
        assert_eq!(scratch.snapshot().await, before);
        assert_eq!(records(scratch).await, rows);
        assert_eq!(ledger(scratch).await, ledger_before);
        // The previous schema's writers still write, so nothing was half applied.
        sqlx::query("UPDATE mash.machines SET record_revision=record_revision+1")
            .execute(&earlier)
            .await
            .unwrap();
        earlier.close().await;

        sqlx::query("DROP VIEW mash_analytics_v1.memory_links")
            .execute(&scratch.administrator)
            .await
            .unwrap();
        let store = HistoryStore::open(&scratch.url).await.unwrap();
        assert_eq!(
            ledger(scratch).await.last(),
            Some(&(schema_version(), true))
        );
        store.pool.close().await;
    })
    .await;
}
