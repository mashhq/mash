//! Schema 32 upgrades the previous schema in place: every stored row keeps
//! what it had, the project tables appear empty, and a record revision can
//! say where a move took it from. The renames stored chats show are found
//! by the service afterwards, not by the migration. The previous release's
//! writers are fenced, and an interrupted upgrade leaves the previous schema
//! as it was.
use super::super::*;
use super::scratch::Scratch;
use super::start_upgrade::{applied, code, ledger, urls, writer};

/// The schema before 32, whichever this build holds.
fn previous() -> i64 {
    MIGRATIONS
        .iter()
        .map(|migration| migration.version)
        .filter(|version| *version < 32)
        .max()
        .unwrap()
}

/// A database at the previous schema: one folder's chats under the address
/// its repository had and the one it has now, and a record under each.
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
         INSERT INTO mash.chats(group_id,node_id,id,provider,project,repository,created_at) VALUES
             ('upgrade','node','first','codex','/src/mash','https://github.com/kojah/mash.git',1000),
             ('upgrade','node','second','codex','/src/mash','git@github.com:MashHQ/mash.git',2000),
             ('upgrade','node','bare','claude-code','/src/mash',NULL,4000);
         INSERT INTO mash.records(group_id,node_id,id,owner,kind,scope,display_scope,revision) VALUES
             ('upgrade','node','old','owner','note','{\"kind\":\"repository\",\"identity\":\"https://github.com/kojah/mash.git\"}','{}',1),
             ('upgrade','node','mine','owner','note','{\"kind\":\"personal\"}','{}',1);
         INSERT INTO mash.record_revisions(group_id,node_id,record_id,revision,body,display_body,recorded_at,statement_lower)
             VALUES('upgrade','node','old',1,'{}','{\"details\":{\"state\":\"active\"}}',1000,'old'::bytea);",
    )
    .execute(&pool)
    .await
    .unwrap();
    pool
}

/// Every stored chat, record and revision, without the column schema 32 adds.
async fn stored(scratch: &Scratch) -> serde_json::Value {
    sqlx::query_scalar(
        "SELECT jsonb_build_object(
             'chats',(SELECT jsonb_agg((to_jsonb(c)-'delivery')-'main_project'-'references_version'-'sessions_version'-'spans_version'-'programs_version' ORDER BY id) FROM mash.chats c),
             'records',(SELECT jsonb_agg(to_jsonb(r) ORDER BY id) FROM mash.records r),
             'revisions',(SELECT jsonb_agg(to_jsonb(v)-'moved_from' ORDER BY record_id,revision) FROM mash.record_revisions v))",
    )
    .fetch_one(&scratch.administrator)
    .await
    .unwrap()
}

#[tokio::test]
#[ignore = "requires disposable PostgreSQL with CREATEDB via MASH_TEST_POSTGRES_URL"]
async fn postgres_history_schema_32_adds_projects_and_keeps_every_row() {
    let (url, admin) = urls();
    Scratch::run("mash_projects_upgrade", &url, &admin, async |scratch| {
        let earlier = earlier_schema(scratch).await;
        let before = stored(scratch).await;

        let store = HistoryStore::open(&scratch.url).await.unwrap();
        assert_eq!(ledger(scratch).await, applied());
        assert!(ledger(scratch).await.contains(&(32, true)));
        assert_eq!(stored(scratch).await, before);
        // The migration writes no alias and no revision says it was moved.
        let counts: (i64, i64, i64) = sqlx::query_as(
            "SELECT (SELECT count(*) FROM mash.project_aliases),(SELECT count(*) FROM mash.projects),
                    (SELECT count(*) FROM mash.record_revisions WHERE moved_from IS NOT NULL)",
        )
        .fetch_one(&scratch.administrator)
        .await
        .unwrap();
        assert_eq!(counts, (0, 0, 0));
        // The restricted reader reaches neither table.
        let granted: Vec<bool> = sqlx::query_scalar(
            "SELECT has_table_privilege('mash_analytics_reader', relation, 'SELECT')
             FROM unnest(ARRAY['mash.projects','mash.project_aliases']) relation",
        )
        .fetch_all(&scratch.administrator)
        .await
        .unwrap();
        assert_eq!(granted, [false, false]);

        // The service finds the rename the stored chats show, and stored
        // rows stay as they were.
        store.detect_renames().await.unwrap();
        let aliases: Vec<(String, String, String, String, String)> = sqlx::query_as(
            "SELECT kind,node_id,value,project_key,source FROM mash.project_aliases",
        )
        .fetch_all(&scratch.administrator)
        .await
        .unwrap();
        assert_eq!(
            aliases,
            [(
                "repository".to_owned(),
                String::new(),
                "github.com/kojah/mash".to_owned(),
                "github.com/mashhq/mash".to_owned(),
                "detected".to_owned()
            )]
        );
        assert_eq!(stored(scratch).await, before);

        // The previous release's writers are fenced; reading is not.
        let error = sqlx::query("UPDATE mash.chats SET title=title")
            .execute(&earlier)
            .await
            .unwrap_err();
        assert_eq!(code(&error).as_deref(), Some("MSH01"));
        let chats: i64 = sqlx::query_scalar("SELECT count(*) FROM mash.chats")
            .fetch_one(&earlier)
            .await
            .unwrap();
        assert_eq!(chats, 3);
        earlier.close().await;
        store.pool.close().await;
    })
    .await;
}

#[tokio::test]
#[ignore = "requires disposable PostgreSQL with CREATEDB via MASH_TEST_POSTGRES_URL"]
async fn postgres_history_interrupted_schema_32_upgrade_leaves_the_previous_schema_unchanged() {
    let (url, admin) = urls();
    Scratch::run("mash_projects_interrupted", &url, &admin, async |scratch| {
        let earlier = earlier_schema(scratch).await;
        // The upgrade's last statement fails after both tables exist.
        sqlx::query("ALTER TABLE mash.record_revisions ADD COLUMN moved_from text")
            .execute(&scratch.administrator)
            .await
            .unwrap();
        let before = scratch.snapshot().await;
        let ledger_before = ledger(scratch).await;
        let error = HistoryStore::open(&scratch.url).await.err().unwrap();
        assert_eq!(error.error.kind, crate::ErrorKind::SchemaIncompatible);
        assert_eq!(scratch.snapshot().await, before);
        assert_eq!(ledger(scratch).await, ledger_before);
        // The previous schema's writers still write, so nothing was half applied.
        sqlx::query("UPDATE mash.chats SET title=title")
            .execute(&earlier)
            .await
            .unwrap();
        earlier.close().await;

        sqlx::query("ALTER TABLE mash.record_revisions DROP COLUMN moved_from")
            .execute(&scratch.administrator)
            .await
            .unwrap();
        let store = HistoryStore::open(&scratch.url).await.unwrap();
        assert_eq!(ledger(scratch).await, applied());
        store.pool.close().await;
    })
    .await;
}
