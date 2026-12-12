//! Schema 32 upgrades the previous schema in place: every stored row keeps
//! what it had, chats and records gain an empty `project_id`, and the
//! service's first derivation gives the stored rows their projects without
//! rewriting what was uploaded. The previous release's writers are fenced,
//! and an interrupted upgrade leaves the previous schema as it was.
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

/// A database at the previous schema: one repository under an address it
/// had before and the one it has now, in three spellings, a chat without an
/// address in the same folder, one elsewhere, and a record under each
/// address and one for the person.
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
             ('upgrade','node','third','copilot','/src/mash-worktrees/topic','mashhq/mash',3000),
             ('upgrade','node','bare','claude-code','/src/mash',NULL,4000),
             ('upgrade','node','elsewhere','claude-code','/tmp/scratch',NULL,5000);
         INSERT INTO mash.chats(group_id,node_id,id,provider,project,subagent,parent_chat_id,created_at)
             VALUES('upgrade','node','helper','claude-code','/tmp/agent','{}','second',6000);
         INSERT INTO mash.records(group_id,node_id,id,owner,kind,scope,display_scope,revision) VALUES
             ('upgrade','node','old','owner','note','{\"kind\":\"repository\",\"identity\":\"https://github.com/kojah/mash.git\"}','{}',1),
             ('upgrade','node','new','owner','note','{\"kind\":\"repository\",\"identity\":\"https://github.com/mashhq/mash\"}','{}',1),
             ('upgrade','node','path','owner','note','{\"kind\":\"local_project\",\"path\":\"/src/mash\"}','{}',1),
             ('upgrade','node','chat','owner','note','{\"kind\":\"chat\",\"id\":\"third\"}','{}',1),
             ('upgrade','node','mine','owner','note','{\"kind\":\"personal\"}','{}',1);",
    )
    .execute(&pool)
    .await
    .unwrap();
    pool
}

/// Every stored chat and record, without the columns schema 32 adds.
async fn stored(scratch: &Scratch) -> serde_json::Value {
    sqlx::query_scalar(
        "SELECT jsonb_build_object(
             'chats',(SELECT jsonb_agg(to_jsonb(c)-'project_id'-'checkout_root'-'checkout_main' ORDER BY id) FROM mash.chats c),
             'records',(SELECT jsonb_agg(to_jsonb(r)-'project_id' ORDER BY id) FROM mash.records r))",
    )
    .fetch_one(&scratch.administrator)
    .await
    .unwrap()
}

async fn assigned(scratch: &Scratch, table: &str) -> Vec<(String, Option<String>)> {
    sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "SELECT id,project_id FROM mash.{table} ORDER BY id"
    )))
    .fetch_all(&scratch.administrator)
    .await
    .unwrap()
}

#[tokio::test]
#[ignore = "requires disposable PostgreSQL with CREATEDB via MASH_TEST_POSTGRES_URL"]
async fn postgres_history_schema_32_adds_projects_and_derives_them_for_stored_rows() {
    let (url, admin) = urls();
    Scratch::run("mash_projects_upgrade", &url, &admin, async |scratch| {
        let earlier = earlier_schema(scratch).await;
        let before = stored(scratch).await;
        let chat_columns: Vec<String> = sqlx::query_scalar(
            "SELECT attname::text FROM pg_attribute WHERE attrelid='mash_analytics_v1.chats'::regclass AND attnum>0 ORDER BY attnum",
        )
        .fetch_all(&scratch.administrator)
        .await
        .unwrap();

        let store = HistoryStore::open(&scratch.url).await.unwrap();
        assert_eq!(ledger(scratch).await, applied());
        assert!(ledger(scratch).await.contains(&(32, true)));
        // The migration assigns nothing and changes no stored value.
        assert_eq!(stored(scratch).await, before);
        assert!(assigned(scratch, "chats").await.iter().all(|row| row.1.is_none()));
        // The released views keep their columns in place and gain two.
        let now: Vec<String> = sqlx::query_scalar(
            "SELECT attname::text FROM pg_attribute WHERE attrelid='mash_analytics_v1.chats'::regclass AND attnum>0 ORDER BY attnum",
        )
        .fetch_all(&scratch.administrator)
        .await
        .unwrap();
        assert_eq!(now[..chat_columns.len()], chat_columns[..]);
        assert_eq!(now[chat_columns.len()..], ["project_id", "project_name"]);
        let granted: Vec<bool> = sqlx::query_scalar(
            "SELECT has_table_privilege('mash_analytics_reader', relation, 'SELECT')
             FROM unnest(ARRAY['mash_analytics_v1.projects','mash_analytics_v1.project_identifiers',
                               'mash.projects','mash.project_identifiers','mash.project_decisions']) relation",
        )
        .fetch_all(&scratch.administrator)
        .await
        .unwrap();
        assert_eq!(granted, [true, true, false, false, false]);

        // The service's first derivation: one project for the repository
        // under all its addresses and spellings.
        store.derive_projects().await.unwrap();
        assert_eq!(stored(scratch).await, before);
        let chats = assigned(scratch, "chats").await;
        let project = chats.iter().find(|row| row.0 == "first").unwrap().1.clone();
        assert!(project.is_some());
        let of = |rows: &[(String, Option<String>)], id: &str| {
            rows.iter().find(|row| row.0 == id).unwrap().1.clone()
        };
        for id in ["second", "third", "bare", "helper"] {
            assert_eq!(of(&chats, id), project, "{id}");
        }
        assert_eq!(of(&chats, "elsewhere"), None);
        let records = assigned(scratch, "records").await;
        for id in ["old", "new", "path", "chat"] {
            assert_eq!(of(&records, id), project, "{id}");
        }
        assert_eq!(of(&records, "mine"), None);
        let identifiers: Vec<(String, String, String)> = sqlx::query_as(
            "SELECT kind,value,reason FROM mash.project_identifiers ORDER BY kind DESC,value",
        )
        .fetch_all(&scratch.administrator)
        .await
        .unwrap();
        let row = |kind: &str, value: &str, reason: &str| {
            (kind.to_owned(), value.to_owned(), reason.to_owned())
        };
        assert_eq!(
            identifiers,
            [
                row("repository", "github.com/kojah/mash", "first_seen"),
                row("repository", "github.com/mashhq/mash", "same_folder"),
                row("folder", "/src/mash", "seen_with_repository"),
                row("folder", "/src/mash-worktrees/topic", "seen_with_repository"),
            ]
        );
        let (name, colour): (String, Option<String>) =
            sqlx::query_as("SELECT name,colour FROM mash.projects")
                .fetch_one(&scratch.administrator)
                .await
                .unwrap();
        assert_eq!((name.as_str(), colour.as_deref()), ("mash", Some("chart-1")));
        // Deriving again changes nothing, not even the revision.
        let revision: i64 = sqlx::query_scalar("SELECT revision FROM mash.project_state")
            .fetch_one(&scratch.administrator)
            .await
            .unwrap();
        sqlx::query("UPDATE mash.project_state SET derived_version=0")
            .execute(&scratch.administrator)
            .await
            .unwrap();
        store.derive_projects().await.unwrap();
        let again: i64 = sqlx::query_scalar("SELECT revision FROM mash.project_state")
            .fetch_one(&scratch.administrator)
            .await
            .unwrap();
        assert_eq!(again, revision);
        assert_eq!(assigned(scratch, "chats").await, chats);

        // The previous release's writers are fenced; reading is not.
        let error = sqlx::query("UPDATE mash.chats SET title=title")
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
async fn postgres_history_interrupted_schema_32_upgrade_leaves_the_previous_schema_unchanged() {
    let (url, admin) = urls();
    Scratch::run("mash_projects_interrupted", &url, &admin, async |scratch| {
        let earlier = earlier_schema(scratch).await;
        // The upgrade's last view fails after every table and column exists.
        sqlx::query("CREATE VIEW mash_analytics_v1.project_identifiers AS SELECT 1 AS taken")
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

        sqlx::query("DROP VIEW mash_analytics_v1.project_identifiers")
            .execute(&scratch.administrator)
            .await
            .unwrap();
        let store = HistoryStore::open(&scratch.url).await.unwrap();
        assert_eq!(ledger(scratch).await, applied());
        store.pool.close().await;
    })
    .await;
}
