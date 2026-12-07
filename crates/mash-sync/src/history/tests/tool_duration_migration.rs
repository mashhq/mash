use super::super::*;
use crate::{message_context::MessageContext, role::Role, tools::Activity};
use futures_util::FutureExt;
use sqlx::{AssertSqlSafe, migrate::Migrator};
use std::panic::AssertUnwindSafe;

const VOCABULARY: &str = include_str!("../../../migrations/21_derived_tool_durations.sql");
const ROWS: &str = "SELECT id,duration_ms::text,started_at,duration_source,duration_status
     FROM mash.tool_activity WHERE group_id=$1 AND node_id=$2 ORDER BY id";

type Row = (String, Option<String>, Option<i64>, Option<String>, String);

fn messages(tools: bool) -> Vec<crate::shared::protocol::MessageRecord> {
    let mut call = super::message("call", 1, Role::Assistant);
    let mut result = super::message("result", 2, Role::Tool);
    result.created_at = Some(5_000);
    if tools {
        call.tools = Activity::call(Some("Bash"), Some("a"), None);
        result.tools = Activity::result(Some("a"), Some(false));
    }
    call.context = MessageContext::Parent {
        id: "prompt".into(),
    };
    result.context = MessageContext::Parent { id: "call".into() };
    let mut prompt = super::message("prompt", 0, Role::User);
    prompt.context = MessageContext::Root;
    vec![prompt, call, result]
}

async fn rows(pool: &PgPool, identity: &Identity) -> Vec<Row> {
    sqlx::query_as(ROWS)
        .bind(&identity.group_id)
        .bind(&identity.node_id)
        .fetch_all(pool)
        .await
        .unwrap()
}

async fn transcript(store: &HistoryStore, identity: &Identity) -> serde_json::Value {
    serde_json::to_value(store.chat_messages(identity, "chat").await.unwrap()).unwrap()
}

/// What a schema-20 build stored for a call its agent did not time.
async fn store_derived(pool: &PgPool, identity: &Identity) -> Result<(), sqlx::Error> {
    sqlx::query(
        "INSERT INTO mash.tool_activity(group_id,node_id,id,chat_id,call_message_id,
            result_message_id,pairing_status,duration_ms,duration_source,duration_status)
         VALUES($1,$2,'estimate','chat','call','result','paired',3000,'message_boundaries','derived')",
    )
    .bind(&identity.group_id)
    .bind(&identity.node_id)
    .execute(pool)
    .await
    .map(|_| ())
}

async fn upgrade(old: &HistoryStore, identity: &Identity, url: &str) {
    let before = rows(&old.pool, identity).await;
    assert_eq!(
        before,
        [("call:call:0".into(), None, None, None, "missing".into())]
    );
    let history = transcript(old, identity).await;
    let violation = store_derived(&old.pool, identity).await.unwrap_err();
    assert_eq!(
        violation.as_database_error().unwrap().code().as_deref(),
        Some("23514")
    );

    // A failed attempt leaves schema 20 exactly as it was.
    let mut migration = old.pool.begin().await.unwrap();
    sqlx::raw_sql(VOCABULARY)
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
    assert!(store_derived(&old.pool, identity).await.is_err());
    assert_eq!(rows(&old.pool, identity).await, before);
    let mut retained = old.pool.acquire().await.unwrap();
    old.check_in(identity).await.unwrap();

    let current = HistoryStore::open(url).await.unwrap();
    let version: i64 = sqlx::query_scalar("SELECT max(version) FROM public._sqlx_migrations")
        .fetch_one(&current.pool)
        .await
        .unwrap();
    assert_eq!(version, schema_version());
    // The upgrade rewrites no history and no stored tool row.
    assert_eq!(rows(&current.pool, identity).await, before);
    assert_eq!(transcript(&current, identity).await, history);

    // The schema-20 connection reads as before and can no longer write.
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

    // The current build's next write of the chat stores the estimate, and a
    // repeated start changes nothing.
    let mut writer = current.write(identity).await.unwrap();
    replace_chat(&mut writer, identity, &super::chat(), &messages(true))
        .await
        .unwrap();
    writer.commit().await.unwrap();
    let derived: Vec<Row> = vec![(
        "call:call:0".into(),
        Some("3000".into()),
        Some(2_000),
        Some("message_boundaries".into()),
        "derived".into(),
    )];
    assert_eq!(rows(&current.pool, identity).await, derived);
    migrate(&current.pool, &MIGRATIONS).await.unwrap();
    assert_eq!(rows(&current.pool, identity).await, derived);
    // Vocabulary outside the widened sets is still refused.
    assert!(
        sqlx::query("UPDATE mash.tool_activity SET duration_status='guessed' WHERE group_id=$1")
            .bind(&identity.group_id)
            .execute(&current.pool)
            .await
            .is_err()
    );
    current.retire(identity).await.unwrap();
    current.pool.close().await;
}

#[tokio::test]
#[ignore = "requires disposable PostgreSQL with CREATEDB via MASH_TEST_POSTGRES_URL"]
async fn postgres_tool_duration_migration_preserves_rows_and_fences_schema20_writers() {
    let url = std::env::var("MASH_TEST_POSTGRES_URL").unwrap();
    let options = connection_options(&url).unwrap();
    let admin_url = std::env::var("MASH_TEST_POSTGRES_ADMIN_URL").unwrap_or_else(|_| url.clone());
    let admin_options = connection_options(&admin_url).unwrap();
    let admin = PgPoolOptions::new()
        .max_connections(1)
        .connect_with(admin_options.clone())
        .await
        .unwrap();
    let name = format!("mash_duration_{}", &token().unwrap()[..24]);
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
                sqlx::query("SET mash.writer_schema='20'")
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
                .filter(|migration| migration.version <= 20)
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
        // This build cannot store its estimate under schema 20, so the tool
        // row is written as the schema-20 build derived it.
        let mut writer = old.write(&identity).await.unwrap();
        replace_chat(&mut writer, &identity, &super::chat(), &messages(false))
            .await
            .unwrap();
        writer.commit().await.unwrap();
        sqlx::query(
            "INSERT INTO mash.tool_activity(group_id,node_id,id,chat_id,call_message_id,
                result_message_id,pairing_status,duration_status)
             VALUES($1,$2,'call:call:0','chat','call','result','paired','missing')",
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
