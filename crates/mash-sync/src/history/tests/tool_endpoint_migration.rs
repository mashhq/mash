use super::super::*;
use crate::{message_context::MessageContext, role::Role, tools::Activity};
use futures_util::FutureExt;
use sqlx::{AssertSqlSafe, migrate::Migrator};
use std::panic::AssertUnwindSafe;

const ENDPOINTS: &str = include_str!("../../../migrations/22_tool_endpoint_times.sql");
const ROWS: &str = "SELECT id,duration_ms::text,started_at,duration_source,duration_status
     FROM mash.tool_activity WHERE group_id=$1 AND node_id=$2 ORDER BY id";
const STORED: &str = "SELECT id,call_created_at,call_turn_id,result_created_at,result_turn_id
     FROM mash.tool_activity WHERE group_id=$1 AND node_id=$2 ORDER BY id";

type Row = (String, Option<String>, Option<i64>, Option<String>, String);
type Endpoints = (
    String,
    Option<i64>,
    Option<String>,
    Option<i64>,
    Option<String>,
);

/// A prompt, a call and its result, and a second call whose message has no
/// timestamp and no result.
fn messages(tools: bool) -> Vec<crate::shared::protocol::MessageRecord> {
    let mut prompt = super::message("prompt", 0, Role::User);
    prompt.context = MessageContext::Root;
    let mut call = super::message("call", 1, Role::Assistant);
    let mut result = super::message("result", 2, Role::Tool);
    result.created_at = Some(5_000);
    let mut undated = super::message("undated", 3, Role::Assistant);
    undated.created_at = None;
    if tools {
        call.tools = Activity::call(Some("Bash"), Some("a"), None);
        result.tools = Activity::result(Some("a"), Some(false));
        undated.tools = Activity::call(Some("Bash"), Some("b"), None);
    }
    call.context = MessageContext::Parent {
        id: "prompt".into(),
    };
    result.context = MessageContext::Parent { id: "call".into() };
    undated.context = MessageContext::Parent {
        id: "result".into(),
    };
    vec![prompt, call, result, undated]
}

async fn rows(pool: &PgPool, identity: &Identity) -> Vec<Row> {
    sqlx::query_as(ROWS)
        .bind(&identity.group_id)
        .bind(&identity.node_id)
        .fetch_all(pool)
        .await
        .unwrap()
}

async fn stored(pool: &PgPool, identity: &Identity) -> Vec<Endpoints> {
    sqlx::query_as(STORED)
        .bind(&identity.group_id)
        .bind(&identity.node_id)
        .fetch_all(pool)
        .await
        .unwrap()
}

/// Each row's endpoints as its chat's messages hold them.
async fn expected(pool: &PgPool, identity: &Identity) -> Vec<Endpoints> {
    let mut endpoints = Vec::new();
    for (id, call, result) in [
        ("call:call:0", Some("call"), Some("result")),
        ("undated:call:0", Some("undated"), None),
    ] {
        let mut row: Endpoints = (id.into(), None, None, None, None);
        for (message, called) in [(call, true), (result, false)] {
            let Some(message) = message else { continue };
            let (created_at, turn_id): (Option<i64>, Option<String>) = sqlx::query_as(
                "SELECT created_at,turn_id FROM mash.messages
                 WHERE group_id=$1 AND node_id=$2 AND id=$3",
            )
            .bind(&identity.group_id)
            .bind(&identity.node_id)
            .bind(message)
            .fetch_one(pool)
            .await
            .unwrap();
            if called {
                (row.1, row.2) = (created_at, turn_id);
            } else {
                (row.3, row.4) = (created_at, turn_id);
            }
        }
        endpoints.push(row);
    }
    // The fixture gives the migration something to fill and something to leave.
    assert_eq!((endpoints[0].1, endpoints[0].3), (Some(2_000), Some(5_000)));
    assert!(endpoints[0].2.is_some());
    assert_eq!((endpoints[1].1, endpoints[1].3), (None, None));
    endpoints
}

async fn endpoint_columns(pool: &PgPool) -> i64 {
    sqlx::query_scalar(
        "SELECT count(*) FROM information_schema.columns
         WHERE table_schema='mash' AND table_name='tool_activity'
           AND column_name IN ('call_created_at','call_turn_id','result_created_at','result_turn_id')",
    )
    .fetch_one(pool)
    .await
    .unwrap()
}

async fn transcript(store: &HistoryStore, identity: &Identity) -> serde_json::Value {
    serde_json::to_value(store.chat_messages(identity, "chat").await.unwrap()).unwrap()
}

async fn upgrade(old: &HistoryStore, identity: &Identity, url: &str) {
    let before = rows(&old.pool, identity).await;
    assert_eq!(before.len(), 2);
    let history = transcript(old, identity).await;
    assert_eq!(endpoint_columns(&old.pool).await, 0);

    // A failed attempt leaves schema 21 exactly as it was.
    let mut migration = old.pool.begin().await.unwrap();
    sqlx::raw_sql(ENDPOINTS)
        .execute(&mut *migration)
        .await
        .unwrap();
    assert!(
        sqlx::query("SELECT 1/0")
            .execute(&mut *migration)
            .await
            .is_err()
    );
    migration.rollback().await.unwrap();
    assert_eq!(endpoint_columns(&old.pool).await, 0);
    assert_eq!(rows(&old.pool, identity).await, before);
    let mut retained = old.pool.acquire().await.unwrap();
    old.check_in(identity).await.unwrap();

    let current = HistoryStore::open(url).await.unwrap();
    let version: i64 = sqlx::query_scalar("SELECT max(version) FROM public._sqlx_migrations")
        .fetch_one(&current.pool)
        .await
        .unwrap();
    assert_eq!(version, schema_version());
    // The upgrade rewrites no history and no earlier column of a tool row,
    // and gives every stored row its endpoints' time and turn.
    assert_eq!(rows(&current.pool, identity).await, before);
    assert_eq!(transcript(&current, identity).await, history);
    let filled = expected(&current.pool, identity).await;
    assert_eq!(stored(&current.pool, identity).await, filled);
    let exposed: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM information_schema.columns
         WHERE table_schema='mash_analytics_v1' AND table_name='tool_calls'
           AND column_name IN ('call_created_at','call_turn_id','result_created_at','result_turn_id')",
    )
    .fetch_one(&current.pool)
    .await
    .unwrap();
    assert_eq!(exposed, 4);

    // The schema-21 connection reads as before and can no longer write.
    let error = sqlx::query("UPDATE mash.machines SET revision=revision+1 WHERE group_id='absent'")
        .execute(&mut *retained)
        .await
        .unwrap_err();
    assert_eq!(
        error.as_database_error().unwrap().code().as_deref(),
        Some("MSH01")
    );
    drop(retained);
    assert_eq!(rows(&old.pool, identity).await, before);

    // The current build's next write of the chat stores the same endpoints
    // itself, and a repeated start changes nothing.
    sqlx::query("DELETE FROM mash.tool_activity WHERE group_id=$1 AND node_id=$2")
        .bind(&identity.group_id)
        .bind(&identity.node_id)
        .execute(&current.pool)
        .await
        .unwrap();
    let mut writer = current.write(identity).await.unwrap();
    replace_chat(&mut writer, identity, &super::chat(), &messages(true))
        .await
        .unwrap();
    writer.commit().await.unwrap();
    let written = expected(&current.pool, identity).await;
    assert_eq!(stored(&current.pool, identity).await, written);
    migrate(&current.pool, &MIGRATIONS).await.unwrap();
    assert_eq!(stored(&current.pool, identity).await, written);
    current.retire(identity).await.unwrap();
    current.pool.close().await;
}

#[tokio::test]
#[ignore = "requires disposable PostgreSQL with CREATEDB via MASH_TEST_POSTGRES_URL"]
async fn postgres_tool_endpoint_migration_fills_stored_rows_and_fences_schema21_writers() {
    let url = std::env::var("MASH_TEST_POSTGRES_URL").unwrap();
    let options = connection_options(&url).unwrap();
    let admin_url = std::env::var("MASH_TEST_POSTGRES_ADMIN_URL").unwrap_or_else(|_| url.clone());
    let admin_options = connection_options(&admin_url).unwrap();
    let admin = PgPoolOptions::new()
        .max_connections(1)
        .connect_with(admin_options.clone())
        .await
        .unwrap();
    let name = format!("mash_endpoint_{}", &token().unwrap()[..24]);
    let owner: String = sqlx::query_scalar("SELECT quote_ident($1)")
        .bind(options.get_username())
        .fetch_one(&admin)
        .await
        .unwrap();
    sqlx::query(AssertSqlSafe(format!(
        "CREATE DATABASE {name} OWNER {owner}"
    )))
    .execute(&admin)
    .await
    .unwrap();
    let administrator = PgPoolOptions::new()
        .max_connections(1)
        .connect_with(admin_options.database(&name))
        .await
        .unwrap();
    let pool = PgPoolOptions::new()
        .max_connections(4)
        .after_connect(|connection, _| {
            Box::pin(async move {
                sqlx::query("SET mash.writer_schema='21'")
                    .execute(connection)
                    .await?;
                Ok(())
            })
        })
        .connect_with(options.clone().database(&name))
        .await
        .unwrap();
    let mut current_url = reqwest::Url::parse(&url).unwrap();
    current_url.set_path(&name);
    let outcome = AssertUnwindSafe(async {
        super::hypercore_migrations::install(&administrator, options.get_username()).await;
        let previous = Migrator::with_migrations(
            MIGRATIONS
                .iter()
                .filter(|migration| migration.version <= 21)
                .cloned()
                .collect(),
        );
        migrate(&pool, &previous).await.unwrap();
        let old = HistoryStore {
            pool: pool.clone(),
            analytics_pool: None,
        };
        let identity = Identity {
            group_id: token().unwrap(),
            node_id: "node".into(),
            generation: String::new(),
            dimensions: 384,
        };
        old.admit(&identity).await.unwrap();
        // This build writes a tool row with its endpoints, which schema 21
        // has no columns for, so the rows are stored as a schema-21 build
        // derived them.
        let mut writer = old.write(&identity).await.unwrap();
        replace_chat(&mut writer, &identity, &super::chat(), &messages(false))
            .await
            .unwrap();
        writer.commit().await.unwrap();
        sqlx::query(
            "INSERT INTO mash.tool_activity(group_id,node_id,id,chat_id,tool_name,call_message_id,
                result_message_id,pairing_status,duration_ms,started_at,completed_at,
                duration_source,duration_message_id,duration_status)
             VALUES($1,$2,'call:call:0','chat','Bash','call','result','paired',3000,2000,5000,
                    'message_boundaries','result','derived'),
                   ($1,$2,'undated:call:0','chat','Bash','undated',NULL,'call_only',NULL,NULL,NULL,
                    NULL,NULL,'missing')",
        )
        .bind(&identity.group_id)
        .bind(&identity.node_id)
        .execute(&pool)
        .await
        .unwrap();
        upgrade(&old, &identity, current_url.as_str()).await;
    })
    .catch_unwind()
    .await;
    pool.close().await;
    administrator.close().await;
    sqlx::query(AssertSqlSafe(format!("DROP DATABASE {name} WITH (FORCE)")))
        .execute(&admin)
        .await
        .unwrap();
    admin.close().await;
    if let Err(panic) = outcome {
        std::panic::resume_unwind(panic);
    }
}
