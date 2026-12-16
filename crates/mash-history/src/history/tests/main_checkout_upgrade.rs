//! Schema 34 upgrades the previous schema in place: every stored chat keeps
//! what it had and gains an empty main checkout, the previous release's
//! writers are fenced, and an interrupted upgrade leaves the previous schema
//! as it was.
use super::super::*;
use super::scratch::Scratch;
use super::start_upgrade::{applied, code, ledger, urls, writer};

/// The schema before 34, whichever this build holds.
fn previous() -> i64 {
    MIGRATIONS
        .iter()
        .map(|migration| migration.version)
        .filter(|version| *version < 34)
        .max()
        .unwrap()
}

/// A database at the previous schema with a chat in a worktree's folder.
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
             ('upgrade','node','topic','codex','/w/atlas-topic',NULL,1000);",
    )
    .execute(&pool)
    .await
    .unwrap();
    pool
}

async fn chats(scratch: &Scratch) -> serde_json::Value {
    sqlx::query_scalar("SELECT jsonb_agg((to_jsonb(c)-'delivery')-'main_project'-'references_version'-'sessions_version'-'spans_version'-'programs_version' ORDER BY id) FROM mash.chats c")
        .fetch_one(&scratch.administrator)
        .await
        .unwrap()
}

#[tokio::test]
#[ignore = "requires disposable PostgreSQL with CREATEDB via MASH_TEST_POSTGRES_URL"]
async fn postgres_history_schema_34_adds_a_chat_s_main_checkout_and_keeps_every_row() {
    let (url, admin) = urls();
    Scratch::run(
        "mash_main_checkout_upgrade",
        &url,
        &admin,
        async |scratch| {
            let earlier = earlier_schema(scratch).await;
            let before = chats(scratch).await;
            let store = HistoryStore::open(&scratch.url).await.unwrap();
            assert_eq!(ledger(scratch).await, applied());
            assert!(ledger(scratch).await.contains(&(34, true)));
            assert_eq!(chats(scratch).await, before);
            let main: Option<Vec<u8>> = sqlx::query_scalar("SELECT main_project FROM mash.chats")
                .fetch_one(&scratch.administrator)
                .await
                .unwrap();
            assert_eq!(main, None);
            let error = sqlx::query("UPDATE mash.chats SET title=title")
                .execute(&earlier)
                .await
                .unwrap_err();
            assert_eq!(code(&error).as_deref(), Some("MSH01"));
            earlier.close().await;
            store.pool.close().await;
        },
    )
    .await;
}

#[tokio::test]
#[ignore = "requires disposable PostgreSQL with CREATEDB via MASH_TEST_POSTGRES_URL"]
async fn postgres_history_interrupted_schema_34_upgrade_leaves_the_previous_schema_unchanged() {
    let (url, admin) = urls();
    Scratch::run(
        "mash_main_checkout_interrupted",
        &url,
        &admin,
        async |scratch| {
            let earlier = earlier_schema(scratch).await;
            // The upgrade's last statement fails after the writer fence moved.
            sqlx::query("ALTER TABLE mash.chats ADD COLUMN main_project bytea")
                .execute(&scratch.administrator)
                .await
                .unwrap();
            let before = scratch.snapshot().await;
            let ledger_before = ledger(scratch).await;
            let error = HistoryStore::open(&scratch.url).await.err().unwrap();
            assert_eq!(error.error.kind, crate::ErrorKind::SchemaIncompatible);
            assert_eq!(scratch.snapshot().await, before);
            assert_eq!(ledger(scratch).await, ledger_before);
            sqlx::query("UPDATE mash.chats SET title=title")
                .execute(&earlier)
                .await
                .unwrap();
            earlier.close().await;

            sqlx::query("ALTER TABLE mash.chats DROP COLUMN main_project")
                .execute(&scratch.administrator)
                .await
                .unwrap();
            let store = HistoryStore::open(&scratch.url).await.unwrap();
            assert_eq!(ledger(scratch).await, applied());
            store.pool.close().await;
        },
    )
    .await;
}
