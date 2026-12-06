use super::super::*;
use futures_util::FutureExt;
use sqlx::{AssertSqlSafe, migrate::Migrator};
use std::panic::AssertUnwindSafe;

const LOOKUP: &str = include_str!("../../../migrations/19_analytics_payload_lookup.sql");

async fn definitions(pool: &PgPool) -> (String, String, i64) {
    sqlx::query_as(
        "SELECT pg_get_viewdef('mash_analytics_v1.message_analytics'::regclass),
                pg_get_functiondef('mash.require_current_writer()'::regprocedure),
                (SELECT max(version) FROM public._sqlx_migrations)",
    )
    .fetch_one(pool)
    .await
    .unwrap()
}

async fn projection(pool: &PgPool) -> Vec<String> {
    sqlx::query_scalar(
        "SELECT row_to_json(m)::text FROM mash.message_analytics m ORDER BY group_id,node_id,id",
    )
    .fetch_all(pool)
    .await
    .unwrap()
}

async fn wait_for_migration(pool: &PgPool) {
    tokio::time::timeout(Duration::from_secs(10), async {
        loop {
            let waiting: bool = sqlx::query_scalar(
                "SELECT EXISTS(SELECT 1 FROM pg_locks WHERE relation='mash.machines'::regclass
                 AND mode='ExclusiveLock' AND NOT granted)",
            )
            .fetch_one(pool)
            .await
            .unwrap();
            if waiting {
                break;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .unwrap();
}

async fn upgrade_after_writer(old: &HistoryStore, identity: &Identity, url: &str) {
    let mut cached = old.pool.acquire().await.unwrap();
    let update = "UPDATE mash.machines SET revision=revision+1 WHERE group_id='absent'";
    sqlx::query(update).execute(&mut *cached).await.unwrap();
    let mut begun = old.pool.begin().await.unwrap();
    let mut admitted = old.write(identity).await.unwrap();
    let url = url.to_owned();
    let upgrade = tokio::spawn(async move { HistoryStore::open(&url).await });
    wait_for_migration(&old.pool).await;
    assert!(!upgrade.is_finished());
    let mut changed = super::message("retained", 0, crate::role::Role::User);
    changed.content = "admitted correction".into();
    changed.projection.clone_from(&changed.content);
    changed.tools.model = crate::tools::ModelAttribution::observed(Some("admitted-model"));
    replace_chat(&mut admitted, identity, &super::chat(), &[changed.clone()])
        .await
        .unwrap();
    admitted.commit().await.unwrap();
    let current = upgrade.await.unwrap().unwrap();
    let actual = current.chat_messages(identity, "chat").await.unwrap();
    assert_eq!(
        serde_json::to_value(actual).unwrap(),
        serde_json::json!([changed])
    );
    super::hypercore::assert_projection(&current, identity).await;
    assert_eq!(definitions(&current.pool).await.2, schema_version());
    let marker: String = sqlx::query_scalar("SELECT current_setting('mash.writer_schema')")
        .fetch_one(&mut *cached)
        .await
        .unwrap();
    assert_eq!(marker, "18");
    let error = sqlx::query(update).execute(&mut *cached).await.unwrap_err();
    assert_eq!(
        error.as_database_error().unwrap().code().as_deref(),
        Some("MSH01")
    );
    drop(cached);

    // This transaction began before migration but held no admission lock. A
    // failing guarded statement must also roll back its earlier local work.
    sqlx::query("UPDATE mash.message_payloads SET content='staged'::bytea WHERE group_id=$1")
        .bind(&identity.group_id)
        .execute(&mut *begun)
        .await
        .unwrap();
    let error = sqlx::query("DELETE FROM mash.chats WHERE group_id=$1")
        .bind(&identity.group_id)
        .execute(&mut *begun)
        .await
        .unwrap_err();
    assert_eq!(
        error.as_database_error().unwrap().code().as_deref(),
        Some("MSH01")
    );
    begun.rollback().await.unwrap();
    assert_eq!(
        current.chat_messages(identity, "chat").await.unwrap()[0].content,
        "admitted correction"
    );
    super::hypercore::assert_projection(&current, identity).await;
    current.retire(identity).await.unwrap();
    current.pool.close().await;
}

#[tokio::test]
#[ignore = "requires disposable TimescaleDB admin and application owner URLs"]
#[expect(
    clippy::too_many_lines,
    reason = "one isolated database lifecycle verifies failed and successful schema18 upgrade boundaries"
)]
async fn postgres_analytics_payload_lookup_migration_preserves_fencing_and_rollback() {
    let owner_url = std::env::var("MASH_TEST_SCHEMA_OWNER_URL").unwrap();
    let owner_options = connection_options(&owner_url).unwrap();
    let admin_options =
        connection_options(&std::env::var("MASH_TEST_POSTGRES_ADMIN_URL").unwrap()).unwrap();
    let admin = PgPoolOptions::new()
        .max_connections(1)
        .connect_with(admin_options.clone())
        .await
        .unwrap();
    let owner: String = sqlx::query_scalar("SELECT quote_ident($1)")
        .bind(owner_options.get_username())
        .fetch_one(&admin)
        .await
        .unwrap();
    let name = format!("mash_payload_{}", &token().unwrap()[..24]);
    sqlx::query(AssertSqlSafe(format!(
        "CREATE DATABASE {name} OWNER {owner} TEMPLATE template0"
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
        .max_connections(5)
        .after_connect(|connection, _| {
            Box::pin(async move {
                sqlx::query("SET mash.writer_schema='18'")
                    .execute(connection)
                    .await?;
                Ok(())
            })
        })
        .connect_with(owner_options.clone().database(&name))
        .await
        .unwrap();
    let mut url = reqwest::Url::parse(&owner_url).unwrap();
    url.set_path(&name);
    let outcome = AssertUnwindSafe(async {
        super::hypercore_migrations::install(&administrator, owner_options.get_username()).await;
        let previous = Migrator::with_migrations(
            MIGRATIONS
                .iter()
                .filter(|migration| migration.version <= 18)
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
        let mut writer = old.write(&identity).await.unwrap();
        replace_chat(
            &mut writer,
            &identity,
            &super::chat(),
            &[super::message("retained", 0, crate::role::Role::User)],
        )
        .await
        .unwrap();
        writer.commit().await.unwrap();
        let mut connection = pool.acquire().await.unwrap();
        super::hypercore::compress(&mut connection, &identity).await;
        drop(connection);
        let before = definitions(&pool).await;
        let rows = projection(&pool).await;
        let mut migration = pool.begin().await.unwrap();
        sqlx::raw_sql(LOOKUP)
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
        let absent: bool =
            sqlx::query_scalar("SELECT to_regclass('mash.authorized_message_analytics') IS NULL")
                .fetch_one(&pool)
                .await
                .unwrap();
        assert!(absent);
        assert_eq!(definitions(&pool).await, before);
        assert_eq!(projection(&pool).await, rows);
        super::hypercore::assert_projection(&old, &identity).await;
        upgrade_after_writer(&old, &identity, url.as_str()).await;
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
