//! Schema 24 upgrades a schema 23 database in place: stored history keeps its
//! identity and text and reads as the person's, the previous release's writers
//! are fenced, an interrupted upgrade leaves schema 23 as it was, and a ledger
//! from a later build is still refused untouched.
use super::super::*;
use super::scratch::Scratch;
use crate::message_context::MessageContext;
use crate::role::Role;
use mash_model::message_origin::MessageOrigin;

fn urls() -> (String, String) {
    let url = std::env::var("MASH_TEST_POSTGRES_URL").unwrap();
    let admin = std::env::var("MASH_TEST_POSTGRES_ADMIN_URL").unwrap_or_else(|_| url.clone());
    (url, admin)
}

fn code(error: &sqlx::Error) -> Option<String> {
    error
        .as_database_error()
        .and_then(sqlx::error::DatabaseError::code)
        .map(std::borrow::Cow::into_owned)
}

/// This build's migrations through `version`, as an earlier build had them.
fn through(version: i64) -> sqlx::migrate::Migrator {
    sqlx::migrate::Migrator::with_migrations(
        MIGRATIONS
            .iter()
            .filter(|migration| migration.version <= version)
            .cloned()
            .collect(),
    )
}

/// An owner's pool that advertises `schema`, as that build's writers do.
async fn writer(scratch: &Scratch, schema: i64) -> PgPool {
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

/// A database at schema 23 holding one chat a schema 23 writer stored: a
/// prompt, Claude Code's interruption marker and an answer.
async fn schema_23(scratch: &Scratch) -> PgPool {
    let pool = writer(scratch, 23).await;
    migrate(&pool, &through(23)).await.unwrap();
    sqlx::raw_sql(
        "INSERT INTO mash.machines(group_id,node_id,instance,record_owner)
             VALUES('upgrade','node','instance','owner');
         INSERT INTO mash.chats(group_id,node_id,id,provider,created_at,updated_at)
             VALUES('upgrade','node','chat','claude-code',1000,2000);
         INSERT INTO mash.messages(group_id,node_id,id,chat_id,ordinal,role,context_parent,
                 created_at,content_fingerprint,dialogue_characters,has_dialogue,projection_present)
             VALUES('upgrade','node','prompt','chat',0,'user','',1000,'f0',5,true,true),
                   ('upgrade','node','marker','chat',1,'user','prompt',1500,'f1',28,true,true),
                   ('upgrade','node','answer','chat',2,'assistant','marker',2000,'f2',4,true,true);
         INSERT INTO mash.message_payloads(group_id,node_id,id,content,projection)
             VALUES('upgrade','node','prompt','hello'::bytea,'hello'::bytea),
                   ('upgrade','node','marker','[Request interrupted by user]'::bytea,
                    '[Request interrupted by user]'::bytea),
                   ('upgrade','node','answer','done'::bytea,'done'::bytea);
         INSERT INTO mash.message_analytics(group_id,node_id,id,chat_id,ordinal,role,
                 context_parent,created_at,content_fingerprint,dialogue_characters,has_dialogue,
                 projection_present,partition_key)
             SELECT group_id,node_id,id,chat_id,ordinal,role,context_parent,created_at,
                    content_fingerprint,dialogue_characters,has_dialogue,projection_present,
                    coalesce(created_at,0)
             FROM mash.messages",
    )
    .execute(&pool)
    .await
    .unwrap();
    pool
}

/// Every stored message row, without the column schema 24 adds.
async fn history(scratch: &Scratch) -> serde_json::Value {
    sqlx::query_scalar(
        "SELECT jsonb_build_object(
             'messages',(SELECT jsonb_agg(to_jsonb(m)-'origin' ORDER BY id) FROM mash.messages m),
             'analytics',(SELECT jsonb_agg(to_jsonb(m)-'origin' ORDER BY id)
                          FROM mash.message_analytics m),
             'payloads',(SELECT jsonb_agg(to_jsonb(p) ORDER BY id) FROM mash.message_payloads p))",
    )
    .fetch_one(&scratch.administrator)
    .await
    .unwrap()
}

async fn ledger(scratch: &Scratch) -> Vec<(i64, bool)> {
    sqlx::query_as("SELECT version,success FROM public._sqlx_migrations ORDER BY version")
        .fetch_all(&scratch.administrator)
        .await
        .unwrap()
}

#[tokio::test]
#[ignore = "requires disposable PostgreSQL with CREATEDB via MASH_TEST_POSTGRES_URL"]
async fn postgres_history_schema_24_upgrades_23_in_place_and_keeps_history() {
    let (url, admin) = urls();
    Scratch::run("mash_origin_upgrade", &url, &admin, async |scratch| {
        let earlier = schema_23(scratch).await;
        let before = history(scratch).await;
        assert_eq!(ledger(scratch).await, [(23, true)]);

        let store = HistoryStore::open(&scratch.url).await.unwrap();
        assert_eq!(
            ledger(scratch).await,
            [
                (23, true),
                (24, true),
                (25, true),
                (26, true),
                (27, true),
                (28, true),
                (29, true)
            ]
        );
        assert_eq!(history(scratch).await, before);
        let origins: Vec<(String, String, String)> = sqlx::query_as(
            "SELECT m.id,m.origin,a.origin FROM mash.messages m
             JOIN mash.message_analytics a USING(group_id,node_id,id) ORDER BY m.id",
        )
        .fetch_all(&scratch.administrator)
        .await
        .unwrap();
        assert!(
            origins
                .iter()
                .all(|(_, stored, analytics)| stored == "person" && analytics == "person"),
            "{origins:?}"
        );
        let identity = Identity {
            group_id: "upgrade".into(),
            node_id: "node".into(),
            generation: String::new(),
            dimensions: 384,
        };
        let read = store.chat_messages(&identity, "chat").await.unwrap();
        assert_eq!(
            read.iter()
                .map(|message| (
                    message.id.as_str(),
                    message.content.as_str(),
                    &message.context,
                    message.origin
                ))
                .collect::<Vec<_>>(),
            [
                (
                    "prompt",
                    "hello",
                    &MessageContext::Root,
                    MessageOrigin::Person
                ),
                (
                    "marker",
                    "[Request interrupted by user]",
                    &MessageContext::Parent {
                        id: "prompt".into()
                    },
                    MessageOrigin::Person
                ),
                (
                    "answer",
                    "done",
                    &MessageContext::Parent {
                        id: "marker".into()
                    },
                    MessageOrigin::Person
                ),
            ]
        );

        // The previous release's writers are fenced; reading is not.
        let error = sqlx::query("UPDATE mash.messages SET ordinal=ordinal WHERE group_id='absent'")
            .execute(&earlier)
            .await
            .unwrap_err();
        assert_eq!(code(&error).as_deref(), Some("MSH01"));
        let count: i64 = sqlx::query_scalar("SELECT count(*) FROM mash.message_details")
            .fetch_one(&earlier)
            .await
            .unwrap();
        assert_eq!(count, 3);
        earlier.close().await;

        stores_origins_on_the_persons_side(scratch, &store, &identity, read).await;
        store.pool.close().await;
    })
    .await;
}

/// After the upgrade this build stores an origin, and only on the person's side.
async fn stores_origins_on_the_persons_side(
    scratch: &Scratch,
    store: &HistoryStore,
    identity: &Identity,
    read: Vec<crate::shared::protocol::MessageRecord>,
) {
    let mut chat = super::chat();
    chat.id = "chat".into();
    chat.provider = crate::provider::Provider::ClaudeCode;
    let mut messages = read;
    messages[1].origin = MessageOrigin::Harness;
    let mut transaction = store.write(identity).await.unwrap();
    replace_chat(&mut transaction, identity, &chat, &messages)
        .await
        .unwrap();
    transaction.commit().await.unwrap();
    let stored: Vec<(String, String)> = sqlx::query_as(
        "SELECT id,origin FROM mash.message_analytics WHERE origin<>'person' ORDER BY id",
    )
    .fetch_all(&scratch.administrator)
    .await
    .unwrap();
    assert_eq!(stored, [("marker".to_owned(), "harness".to_owned())]);
    assert_eq!(
        store.chat_messages(identity, "chat").await.unwrap()[1].origin,
        MessageOrigin::Harness
    );
    let mut answer = messages;
    answer[2].origin = MessageOrigin::Program;
    let mut transaction = store.write(identity).await.unwrap();
    let error = replace_chat(&mut transaction, identity, &chat, &answer)
        .await
        .unwrap_err();
    assert_eq!(error.error.kind, crate::ErrorKind::Usage, "{error:?}");
    transaction.rollback().await.unwrap();
    for statement in [
        "UPDATE mash.messages SET origin='program' WHERE id='answer'",
        "UPDATE mash.messages SET origin='robot' WHERE id='prompt'",
        "UPDATE mash.message_analytics SET origin='program' WHERE id='answer'",
    ] {
        let error = sqlx::query(statement)
            .execute(&store.pool)
            .await
            .unwrap_err();
        assert_eq!(code(&error).as_deref(), Some("23514"), "{statement}");
    }
    assert_eq!(
        store.chat_messages(identity, "chat").await.unwrap()[2].role,
        Role::Assistant
    );
}

#[tokio::test]
#[ignore = "requires disposable PostgreSQL with CREATEDB via MASH_TEST_POSTGRES_URL"]
async fn postgres_history_interrupted_schema_24_upgrade_leaves_schema_23_unchanged() {
    let (url, admin) = urls();
    Scratch::run("mash_origin_interrupted", &url, &admin, async |scratch| {
        let earlier = schema_23(scratch).await;
        // The upgrade's second table change fails after its first one.
        sqlx::query("ALTER TABLE mash.message_analytics ADD COLUMN origin integer")
            .execute(&scratch.administrator)
            .await
            .unwrap();
        let before = scratch.snapshot().await;
        let rows = history(scratch).await;
        let error = HistoryStore::open(&scratch.url).await.err().unwrap();
        assert_eq!(error.error.kind, crate::ErrorKind::SchemaIncompatible);
        assert_eq!(scratch.snapshot().await, before);
        assert_eq!(history(scratch).await, rows);
        assert_eq!(ledger(scratch).await, [(23, true)]);
        // Schema 23's writers still write, so nothing was half applied.
        sqlx::query("UPDATE mash.messages SET ordinal=ordinal WHERE group_id='upgrade'")
            .execute(&earlier)
            .await
            .unwrap();
        earlier.close().await;

        sqlx::query("ALTER TABLE mash.message_analytics DROP COLUMN origin")
            .execute(&scratch.administrator)
            .await
            .unwrap();
        let store = HistoryStore::open(&scratch.url).await.unwrap();
        assert_eq!(
            ledger(scratch).await,
            [
                (23, true),
                (24, true),
                (25, true),
                (26, true),
                (27, true),
                (28, true),
                (29, true)
            ]
        );
        assert_eq!(history(scratch).await, rows);
        store.pool.close().await;
    })
    .await;
}

#[tokio::test]
#[ignore = "requires disposable PostgreSQL with CREATEDB via MASH_TEST_POSTGRES_URL"]
async fn postgres_history_later_schema_than_this_build_is_refused_untouched() {
    let (url, admin) = urls();
    Scratch::run("mash_origin_later", &url, &admin, async |scratch| {
        HistoryStore::open(&scratch.url)
            .await
            .unwrap()
            .pool
            .close()
            .await;
        sqlx::query(
            "INSERT INTO public._sqlx_migrations(version,description,success,checksum,
                 execution_time) VALUES($1,'later',true,'\\x00'::bytea,1)",
        )
        .bind(schema_version() + 1)
        .execute(&scratch.administrator)
        .await
        .unwrap();
        let before = scratch.snapshot().await;
        // Twice: a refused start writes nothing a second start would meet.
        for _ in 0..2 {
            let error = HistoryStore::open(&scratch.url).await.err().unwrap();
            assert_eq!(error.error.kind, crate::ErrorKind::SchemaIncompatible);
            let message = &error.error.message;
            assert!(
                message.contains(&format!("schema {}", schema_version() + 1))
                    && message.contains("newer Mash")
                    && message.contains("left unchanged"),
                "{message}"
            );
            assert_eq!(scratch.snapshot().await, before);
        }
    })
    .await;
}
