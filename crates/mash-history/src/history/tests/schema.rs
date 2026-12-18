//! The one schema this build creates: what a first start leaves, that a
//! failed one leaves nothing, and that only a connection advertising this
//! build's schema may write history.
use super::super::*;
use super::scratch::Scratch;
use super::start_upgrade::applied;
use crate::role::Role;

fn code(error: &sqlx::Error) -> Option<String> {
    error
        .as_database_error()
        .and_then(sqlx::error::DatabaseError::code)
        .map(std::borrow::Cow::into_owned)
}

fn urls() -> (String, String) {
    let url = std::env::var("MASH_TEST_POSTGRES_URL").unwrap();
    let admin = std::env::var("MASH_TEST_POSTGRES_ADMIN_URL").unwrap_or_else(|_| url.clone());
    (url, admin)
}

async fn ledger(scratch: &Scratch) -> Vec<(i64, bool)> {
    sqlx::query_as("SELECT version,success FROM public._sqlx_migrations ORDER BY version")
        .fetch_all(&scratch.administrator)
        .await
        .unwrap()
}

#[tokio::test]
#[ignore = "requires disposable PostgreSQL with CREATEDB via MASH_TEST_POSTGRES_URL"]
async fn postgres_history_empty_database_opens_to_this_builds_ledger_and_reopening_changes_nothing()
{
    let (url, admin) = urls();
    Scratch::run("mash_first", &url, &admin, async |scratch| {
        let empty = scratch.snapshot().await;
        assert_eq!(empty["ledger"], serde_json::Value::Null);
        assert_eq!(empty["catalog"]["schemas"], serde_json::json!(["public"]));
        let store = HistoryStore::open(&scratch.url).await.unwrap();
        let migrations = ledger(scratch).await;
        assert_eq!(
            migrations.last().map(|&(version, _)| version),
            Some(schema_version())
        );
        assert_eq!(migrations, applied());
        let guard: String = sqlx::query_scalar(
            "SELECT pg_get_functiondef('mash.require_current_writer()'::regprocedure)",
        )
        .fetch_one(&store.pool)
        .await
        .unwrap();
        let expected = format!("IS DISTINCT FROM '{}'", schema_version());
        assert!(guard.contains(&expected), "{guard}");
        // The new schema serves a write at once.
        let identity = Identity {
            group_id: "first".into(),
            node_id: "node".into(),
            generation: String::new(),
            dimensions: 384,
        };
        store.admit(&identity).await.unwrap();
        let mut transaction = store.write(&identity).await.unwrap();
        replace_chat(
            &mut transaction,
            &identity,
            &super::chat(),
            &[super::message("prompt", 0, Role::User)],
        )
        .await
        .unwrap();
        transaction.commit().await.unwrap();
        store.pool.close().await;

        let opened = scratch.snapshot().await;
        assert_eq!(
            opened["catalog"]["schemas"],
            serde_json::json!(["mash", "mash_analytics_v1", "mash_diagnostics", "public"])
        );
        for _ in 0..2 {
            let again = HistoryStore::open(&scratch.url).await.unwrap();
            assert_eq!(
                again.chat_messages(&identity, "chat").await.unwrap().len(),
                1
            );
            again.pool.close().await;
            assert_eq!(scratch.snapshot().await, opened);
        }
    })
    .await;
}

#[tokio::test]
#[ignore = "requires disposable PostgreSQL with CREATEDB via MASH_TEST_POSTGRES_URL"]
async fn postgres_history_failed_first_migration_leaves_no_schema_and_can_be_repeated() {
    let (url, admin) = urls();
    Scratch::run("mash_failed", &url, &admin, async |scratch| {
        // The schema's second statement creates this name, after `mash`.
        sqlx::query("CREATE SCHEMA mash_analytics_v1")
            .execute(&scratch.administrator)
            .await
            .unwrap();
        let error = HistoryStore::open(&scratch.url).await.err().unwrap();
        assert_eq!(error.error.kind, ErrorKind::SchemaIncompatible, "{error:?}");
        let state = scratch.snapshot().await;
        assert_eq!(
            state["catalog"]["schemas"],
            serde_json::json!(["mash_analytics_v1", "public"])
        );
        assert_eq!(state["catalog"]["routines"], serde_json::Value::Null);
        // `SQLx` creates its ledger before the migration and records nothing in it.
        assert_eq!(state["ledger"], serde_json::Value::Null);
        sqlx::query("DROP SCHEMA mash_analytics_v1")
            .execute(&scratch.administrator)
            .await
            .unwrap();
        let store = HistoryStore::open(&scratch.url).await.unwrap();
        assert_eq!(ledger(scratch).await, applied());
        store.pool.close().await;
    })
    .await;
}

/// Guarded tables, changed by statements that match no row: the guard
/// answers for the statement, not for its rows.
const GUARDED: [&str; 11] = [
    "UPDATE mash.machines SET revision=revision WHERE group_id='absent'",
    "DELETE FROM mash.machines WHERE group_id='absent'",
    "DELETE FROM mash.projects WHERE group_id='absent'",
    "DELETE FROM mash.project_aliases WHERE group_id='absent'",
    "DELETE FROM mash.project_lookup WHERE group_id='absent'",
    "DELETE FROM mash.usage_events WHERE group_id='absent'",
    "UPDATE mash.chats SET title=title WHERE group_id='absent'",
    "DELETE FROM mash.chats WHERE group_id='absent'",
    "UPDATE mash.messages SET ordinal=ordinal WHERE group_id='absent'",
    "DELETE FROM mash.messages WHERE group_id='absent'",
    "UPDATE mash.report_writing SET state=state WHERE group_id='absent'",
];

#[tokio::test]
#[ignore = "requires disposable PostgreSQL with CREATEDB via MASH_TEST_POSTGRES_URL"]
async fn postgres_history_writer_guard_fences_connections_of_another_schema() {
    let (url, admin) = urls();
    Scratch::run("mash_guard", &url, &admin, async |scratch| {
        let store = HistoryStore::open(&scratch.url).await.unwrap();
        let advertised: String = sqlx::query_scalar("SELECT current_setting('mash.writer_schema')")
            .fetch_one(&store.pool)
            .await
            .unwrap();
        assert_eq!(advertised, schema_version().to_string());
        let identity = Identity {
            group_id: "guard".into(),
            node_id: "node".into(),
            generation: String::new(),
            dimensions: 384,
        };
        store.admit(&identity).await.unwrap();
        let mut transaction = store.write(&identity).await.unwrap();
        replace_chat(
            &mut transaction,
            &identity,
            &super::chat(),
            &[super::message("prompt", 0, Role::User)],
        )
        .await
        .unwrap();
        transaction.commit().await.unwrap();

        // An earlier build's connection, a later build's, and one that
        // advertises nothing.
        let unmarked = PgPoolOptions::new()
            .max_connections(1)
            .connect_with(connection_options(&scratch.url).unwrap())
            .await
            .unwrap();
        for (pool, name) in [
            (scratch.writer(40, 1).await, "40"),
            (scratch.writer(41, 1).await, "41"),
            (scratch.writer(schema_version() + 1, 1).await, "newer"),
            (unmarked, "unmarked"),
        ] {
            for statement in GUARDED {
                let error = sqlx::query(statement).execute(&pool).await.unwrap_err();
                assert_eq!(
                    code(&error).as_deref(),
                    Some("MSH01"),
                    "{name}: {statement}"
                );
            }
            let error = sqlx::query(
                "INSERT INTO mash.machines(group_id,node_id,instance,record_owner)
                 VALUES('fenced','node','instance','owner')",
            )
            .execute(&pool)
            .await
            .unwrap_err();
            assert_eq!(code(&error).as_deref(), Some("MSH01"), "{name}");
            // Work staged before the refused statement goes with its transaction.
            let mut staged = pool.begin().await.unwrap();
            sqlx::query("UPDATE mash.message_payloads SET content='staged'::bytea")
                .execute(&mut *staged)
                .await
                .unwrap();
            let error = sqlx::query("DELETE FROM mash.chats WHERE group_id='guard'")
                .execute(&mut *staged)
                .await
                .unwrap_err();
            assert_eq!(code(&error).as_deref(), Some("MSH01"), "{name}");
            staged.rollback().await.unwrap();
            // Reading is not fenced.
            let chats: i64 = sqlx::query_scalar("SELECT count(*) FROM mash.chats")
                .fetch_one(&pool)
                .await
                .unwrap();
            assert_eq!(chats, 1, "{name}");
            pool.close().await;
        }
        let kept: (i64, i64, i64) = sqlx::query_as(
            "SELECT (SELECT count(*) FROM mash.machines),(SELECT count(*) FROM mash.messages),
                    (SELECT count(*) FROM mash.message_payloads WHERE content='staged'::bytea)",
        )
        .fetch_one(&store.pool)
        .await
        .unwrap();
        assert_eq!(kept, (1, 1, 0));

        // This build's own connections, and any that advertise its schema, write.
        let current = scratch.writer(schema_version(), 1).await;
        for pool in [&store.pool, &current] {
            for statement in GUARDED {
                sqlx::query(statement).execute(pool).await.unwrap();
            }
        }
        current.close().await;
        store.retire(&identity).await.unwrap();
        store.pool.close().await;
    })
    .await;
}

#[tokio::test]
#[ignore = "requires disposable PostgreSQL via MASH_TEST_POSTGRES_URL"]
async fn postgres_tool_activity_refuses_unknown_duration_and_pairing_vocabulary() {
    let store = HistoryStore::for_test().await.unwrap();
    let identity = Identity {
        group_id: token().unwrap(),
        node_id: "vocabulary".into(),
        generation: String::new(),
        dimensions: 384,
    };
    store.admit(&identity).await.unwrap();
    let mut transaction = store.write(&identity).await.unwrap();
    replace_chat(
        &mut transaction,
        &identity,
        &super::chat(),
        &[super::message("call", 0, Role::Assistant)],
    )
    .await
    .unwrap();
    transaction.commit().await.unwrap();
    let insert = "INSERT INTO mash.tool_activity(group_id,node_id,id,chat_id,call_message_id,
            pairing_status,duration_ms,duration_source,duration_status)
         VALUES($1,$2,$3,'chat','call',$4,3000,$5,$6)";
    for (id, pairing, source, status, refused) in [
        (
            "derived",
            "call_only",
            "message_boundaries",
            "derived",
            None,
        ),
        (
            "status",
            "call_only",
            "message_boundaries",
            "guessed",
            Some("23514"),
        ),
        (
            "source",
            "call_only",
            "wall_clock",
            "derived",
            Some("23514"),
        ),
        (
            "pairing",
            "assumed",
            "message_boundaries",
            "derived",
            Some("23514"),
        ),
    ] {
        let outcome = sqlx::query(insert)
            .bind(&identity.group_id)
            .bind(&identity.node_id)
            .bind(id)
            .bind(pairing)
            .bind(source)
            .bind(status)
            .execute(&store.pool)
            .await;
        assert_eq!(
            outcome.as_ref().err().and_then(code).as_deref(),
            refused,
            "{id}"
        );
    }
    store.retire(&identity).await.unwrap();
}
