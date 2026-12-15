//! Schema 25 upgrades a schema 24 database in place: stored chats keep their
//! identity and read as started in an unknown way, the previous release's
//! writers are fenced, and an interrupted upgrade leaves schema 24 as it was.
//! A ledger from a later build is refused untouched (`origin_upgrade.rs`).
use super::super::*;
use super::scratch::Scratch;
use mash_model::chat_start::{ChatStart, StartMode};

pub(super) fn urls() -> (String, String) {
    let url = std::env::var("MASH_TEST_POSTGRES_URL").unwrap();
    let admin = std::env::var("MASH_TEST_POSTGRES_ADMIN_URL").unwrap_or_else(|_| url.clone());
    (url, admin)
}

pub(super) fn code(error: &sqlx::Error) -> Option<String> {
    error
        .as_database_error()
        .and_then(sqlx::error::DatabaseError::code)
        .map(std::borrow::Cow::into_owned)
}

/// An owner's pool that advertises `schema`, as that build's writers do.
pub(super) async fn writer(scratch: &Scratch, schema: i64) -> PgPool {
    PgPoolOptions::new()
        .max_connections(1)
        .after_connect(move |connection, _| {
            Box::pin(async move {
                sqlx::query("SELECT set_config('mash.writer_schema',$1,false)")
                    .bind(schema.to_string())
                    .execute(&mut *connection)
                    .await?;
                sqlx::query("SET search_path = public")
                    .execute(&mut *connection)
                    .await?;
                Ok(())
            })
        })
        .connect_with(connection_options(&scratch.url).unwrap())
        .await
        .unwrap()
}

/// A database at schema 24, as the previous release built it, holding one
/// chat and its prompt.
async fn schema_24(scratch: &Scratch) -> PgPool {
    let pool = writer(scratch, 24).await;
    let earlier = sqlx::migrate::Migrator::with_migrations(
        MIGRATIONS
            .iter()
            .filter(|migration| migration.version <= 24)
            .cloned()
            .collect(),
    );
    migrate(&pool, &earlier).await.unwrap();
    sqlx::raw_sql(
        "INSERT INTO mash.machines(group_id,node_id,instance,record_owner)
             VALUES('upgrade','node','instance','owner');
         INSERT INTO mash.chats(group_id,node_id,id,provider,title,display_title,created_at,updated_at)
             VALUES('upgrade','node','chat','codex','A chat'::bytea,'A chat',1000,2000);
         INSERT INTO mash.messages(group_id,node_id,id,chat_id,ordinal,role,context_parent,
                 created_at,content_fingerprint,dialogue_characters,has_dialogue,projection_present)
             VALUES('upgrade','node','prompt','chat',0,'user','',1000,'f0',5,true,true);
         INSERT INTO mash.message_payloads(group_id,node_id,id,content,projection)
             VALUES('upgrade','node','prompt','hello'::bytea,'hello'::bytea);",
    )
    .execute(&pool)
    .await
    .unwrap();
    pool
}

/// Every stored chat and message row, without the columns schema 25 adds.
async fn history(scratch: &Scratch) -> serde_json::Value {
    sqlx::query_scalar(
        "SELECT jsonb_build_object(
             'chats',(SELECT jsonb_agg((to_jsonb(c)-'delivery')-'started'-'started_via'-'main_project'-'references_version'-'sessions_version'-'spans_version'-'programs_version' ORDER BY id)
                      FROM mash.chats c),
             'messages',(SELECT jsonb_agg(to_jsonb(m)-'digest'-'input' ORDER BY id) FROM mash.messages m),
             'payloads',(SELECT jsonb_agg((to_jsonb(p)-'source') ORDER BY id) FROM mash.message_payloads p))",
    )
    .fetch_one(&scratch.administrator)
    .await
    .unwrap()
}

/// The ledger of a database this build has upgraded: every schema it holds,
/// applied.
pub(super) fn applied() -> Vec<(i64, bool)> {
    MIGRATIONS
        .iter()
        .map(|migration| (migration.version, true))
        .collect()
}

pub(super) async fn ledger(scratch: &Scratch) -> Vec<(i64, bool)> {
    sqlx::query_as("SELECT version,success FROM public._sqlx_migrations ORDER BY version")
        .fetch_all(&scratch.administrator)
        .await
        .unwrap()
}

fn identity() -> Identity {
    Identity {
        group_id: "upgrade".into(),
        node_id: "node".into(),
        generation: String::new(),
        dimensions: 384,
    }
}

#[tokio::test]
#[ignore = "requires disposable PostgreSQL with CREATEDB via MASH_TEST_POSTGRES_URL"]
async fn postgres_history_schema_25_upgrades_24_in_place_and_keeps_history() {
    let (url, admin) = urls();
    Scratch::run("mash_start_upgrade", &url, &admin, async |scratch| {
        let earlier = schema_24(scratch).await;
        let before = history(scratch).await;
        assert_eq!(ledger(scratch).await, [(23, true), (24, true)]);

        let store = HistoryStore::open(&scratch.url).await.unwrap();
        assert_eq!(ledger(scratch).await, applied());
        assert_eq!(history(scratch).await, before);
        let identity = identity();
        let read = store.chat(&identity, "chat").await.unwrap().unwrap();
        assert_eq!(read.title.as_deref(), Some("A chat"));
        assert!(read.started.is_unknown());
        let stored: (String, Option<String>) =
            sqlx::query_as("SELECT started,started_via FROM mash.chats")
                .fetch_one(&scratch.administrator)
                .await
                .unwrap();
        assert_eq!(stored, ("unknown".to_owned(), None));
        let columns: Vec<String> = sqlx::query_scalar(
            "SELECT attname::text FROM pg_attribute
             WHERE attrelid='mash_analytics_v1.chats'::regclass AND attnum>0 AND NOT attisdropped
             ORDER BY attnum",
        )
        .fetch_all(&scratch.administrator)
        .await
        .unwrap();
        // The view keeps every earlier column in place and appends the start.
        // Later schemas may append after them; the order here must hold.
        assert!(
            columns
                .windows(4)
                .any(|four| four == ["is_subagent", "analytical_nul", "started", "started_via"]),
            "{columns:?}"
        );

        // The previous release's writers are fenced; reading is not.
        let error = sqlx::query("UPDATE mash.chats SET title=title WHERE group_id='absent'")
            .execute(&earlier)
            .await
            .unwrap_err();
        assert_eq!(code(&error).as_deref(), Some("MSH01"));
        let count: i64 = sqlx::query_scalar("SELECT count(*) FROM mash.chats")
            .fetch_one(&earlier)
            .await
            .unwrap();
        assert_eq!(count, 1);
        earlier.close().await;

        stores_the_start(scratch, &store, &identity).await;
        store.pool.close().await;
    })
    .await;
}

/// After the upgrade this build stores the start and reads it back, and the
/// columns refuse what it would never write.
async fn stores_the_start(scratch: &Scratch, store: &HistoryStore, identity: &Identity) {
    let mut chat = store.chat(identity, "chat").await.unwrap().unwrap();
    let messages = store.chat_messages(identity, "chat").await.unwrap();
    let mut fingerprints = Vec::new();
    for started in [
        ChatStart::default(),
        ChatStart::new(StartMode::Headless, Some("exec")),
    ] {
        chat.started = started.clone();
        let mut transaction = store.write(identity).await.unwrap();
        replace_chat(&mut transaction, identity, &chat, &messages)
            .await
            .unwrap();
        transaction.commit().await.unwrap();
        assert_eq!(
            store.chat(identity, "chat").await.unwrap().unwrap().started,
            started
        );
        let stored: String =
            sqlx::query_scalar("SELECT fingerprint FROM mash.chats WHERE id='chat'")
                .fetch_one(&scratch.administrator)
                .await
                .unwrap();
        fingerprints.push(stored);
    }
    // Search freshness does not depend on how the chat began.
    assert_eq!(fingerprints[0], fingerprints[1]);
    chat.started = ChatStart {
        mode: StartMode::Headless,
        via: Some("x".repeat(65)),
    };
    let mut transaction = store.write(identity).await.unwrap();
    let error = replace_chat(&mut transaction, identity, &chat, &messages)
        .await
        .unwrap_err();
    assert_eq!(error.error.kind, crate::ErrorKind::Usage, "{error:?}");
    transaction.rollback().await.unwrap();
    for statement in [
        "UPDATE mash.chats SET started='robot' WHERE id='chat'",
        "UPDATE mash.chats SET started_via='' WHERE id='chat'",
        "UPDATE mash.chats SET started_via=repeat('x',65) WHERE id='chat'",
    ] {
        let error = sqlx::query(statement)
            .execute(&store.pool)
            .await
            .unwrap_err();
        assert_eq!(code(&error).as_deref(), Some("23514"), "{statement}");
    }
}

#[tokio::test]
#[ignore = "requires disposable PostgreSQL with CREATEDB via MASH_TEST_POSTGRES_URL"]
async fn postgres_history_interrupted_schema_25_upgrade_leaves_schema_24_unchanged() {
    let (url, admin) = urls();
    Scratch::run("mash_start_interrupted", &url, &admin, async |scratch| {
        let earlier = schema_24(scratch).await;
        // The upgrade's table change fails after it replaced the writer guard.
        sqlx::query("ALTER TABLE mash.chats ADD COLUMN started_via integer")
            .execute(&scratch.administrator)
            .await
            .unwrap();
        let before = scratch.snapshot().await;
        let rows = history(scratch).await;
        let error = HistoryStore::open(&scratch.url).await.err().unwrap();
        assert_eq!(error.error.kind, crate::ErrorKind::SchemaIncompatible);
        assert_eq!(scratch.snapshot().await, before);
        assert_eq!(history(scratch).await, rows);
        assert_eq!(ledger(scratch).await, [(23, true), (24, true)]);
        // Schema 24's writers still write, so nothing was half applied.
        sqlx::query("UPDATE mash.chats SET title=title WHERE group_id='upgrade'")
            .execute(&earlier)
            .await
            .unwrap();
        earlier.close().await;

        sqlx::query("ALTER TABLE mash.chats DROP COLUMN started_via")
            .execute(&scratch.administrator)
            .await
            .unwrap();
        let store = HistoryStore::open(&scratch.url).await.unwrap();
        assert_eq!(ledger(scratch).await, applied());
        assert_eq!(history(scratch).await, rows);
        store.pool.close().await;
    })
    .await;
}
