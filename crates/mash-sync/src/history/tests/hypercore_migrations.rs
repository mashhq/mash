use super::super::*;
use futures_util::FutureExt;
use sqlx::{AssertSqlSafe, migrate::Migrator};
use std::panic::AssertUnwindSafe;

const BOOTSTRAP: &str = include_str!("../../../../../deployment/compose/timescaledb-init.sql");
const PROJECTION: &str = include_str!("../../../migrations/18_message_analytics.sql");

pub(super) async fn install(administrator: &PgPool, owner: &str) {
    let mut transaction = administrator.begin().await.unwrap();
    sqlx::raw_sql(BOOTSTRAP)
        .execute(&mut *transaction)
        .await
        .unwrap();
    let grants: Vec<String> = sqlx::query_scalar(
        "SELECT format('GRANT EXECUTE ON ROUTINE %s TO %I',p.oid::regprocedure,$1)
         FROM pg_proc p JOIN pg_depend d ON d.classid='pg_proc'::regclass
         AND d.objid=p.oid AND d.deptype='e'
         JOIN pg_extension e ON e.oid=d.refobjid AND d.refclassid='pg_extension'::regclass
         WHERE e.extname='timescaledb'",
    )
    .bind(owner)
    .fetch_all(&mut *transaction)
    .await
    .unwrap();
    for grant in grants {
        sqlx::query(AssertSqlSafe(grant))
            .execute(&mut *transaction)
            .await
            .unwrap();
    }
    transaction.commit().await.unwrap();
}

async fn assert_reader_privileges(administrator: &PgPool, owner_url: &str, name: &str) {
    let mut reader_url =
        reqwest::Url::parse(&std::env::var("MASH_TEST_ANALYTICS_POSTGRES_URL").unwrap()).unwrap();
    reader_url.set_path(name);
    let history = HistoryStore::open_with_analytics(owner_url, reader_url.as_str())
        .await
        .unwrap();
    history.analytics_pool.as_ref().unwrap().close().await;
    history.pool.close().await;
    for (change, restore) in [
        (
            "GRANT EXECUTE ON FUNCTION _timescaledb_functions.bloom1_contains_any_hashes(_timescaledb_internal.bloom1,bigint[]) TO mash_analytics_reader",
            "REVOKE EXECUTE ON FUNCTION _timescaledb_functions.bloom1_contains_any_hashes(_timescaledb_internal.bloom1,bigint[]) FROM mash_analytics_reader",
        ),
        (
            "GRANT EXECUTE ON FUNCTION public.timescaledb_pre_restore() TO mash_analytics_reader",
            "REVOKE EXECUTE ON FUNCTION public.timescaledb_pre_restore() FROM mash_analytics_reader",
        ),
        (
            "GRANT EXECUTE ON FUNCTION _timescaledb_functions.bloom1_hash(anyelement) TO mash_analytics_reader",
            "REVOKE EXECUTE ON FUNCTION _timescaledb_functions.bloom1_hash(anyelement) FROM mash_analytics_reader",
        ),
    ] {
        sqlx::query(AssertSqlSafe(change))
            .execute(administrator)
            .await
            .unwrap();
        let error = HistoryStore::open_with_analytics(owner_url, reader_url.as_str())
            .await
            .err()
            .unwrap();
        assert!(
            error
                .error
                .message
                .contains("Apply deployment/compose/timescaledb-init.sql"),
            "{error:?}"
        );
        sqlx::query(AssertSqlSafe(restore))
            .execute(administrator)
            .await
            .unwrap();
    }
    let history = HistoryStore::open_with_analytics(owner_url, reader_url.as_str())
        .await
        .unwrap();
    history.analytics_pool.as_ref().unwrap().close().await;
    history.pool.close().await;
}

async fn upgrade_after_admitted_writer(pool: &PgPool, url: &str) -> HistoryStore {
    let mut cached = pool.acquire().await.unwrap();
    let cached_update = "UPDATE mash.machines SET revision=2 WHERE group_id='absent'";
    sqlx::query(cached_update)
        .execute(&mut *cached)
        .await
        .unwrap();
    let mut begun = pool.begin().await.unwrap();
    let mut admitted = pool.begin().await.unwrap();
    sqlx::query("SELECT node_id FROM mash.machines WHERE group_id='upgrade' FOR UPDATE")
        .execute(&mut *admitted)
        .await
        .unwrap();
    let url = url.to_owned();
    let upgrade = tokio::spawn(async move { HistoryStore::open(&url).await });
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
    assert!(!upgrade.is_finished());
    sqlx::query("UPDATE mash.messages SET model_id='admitted-model' WHERE group_id='upgrade'")
        .execute(&mut *admitted)
        .await
        .unwrap();
    sqlx::query("UPDATE mash.machines SET revision=1 WHERE group_id='upgrade'")
        .execute(&mut *admitted)
        .await
        .unwrap();
    admitted.commit().await.unwrap();
    let store = upgrade.await.unwrap().unwrap();
    let updated: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM mash.message_analytics WHERE group_id='upgrade' AND model_id='admitted-model'",
    ).fetch_one(pool).await.unwrap();
    assert_eq!(updated, 3);
    sqlx::query(
        "UPDATE mash.message_payloads SET content='staged'::bytea WHERE group_id='upgrade'",
    )
    .execute(&mut *begun)
    .await
    .unwrap();
    let error = sqlx::query("DELETE FROM mash.chats WHERE group_id='upgrade'")
        .execute(&mut *begun)
        .await
        .unwrap_err();
    assert!(
        database(error)
            .error
            .message
            .contains("writer is superseded")
    );
    begun.rollback().await.unwrap();
    let changed: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM mash.message_payloads WHERE group_id='upgrade' AND content<>''::bytea",
    ).fetch_one(pool).await.unwrap();
    assert_eq!(changed, 0);
    let error = sqlx::query(cached_update)
        .execute(&mut *cached)
        .await
        .unwrap_err();
    assert!(
        database(error)
            .error
            .message
            .contains("writer is superseded")
    );
    drop(cached);
    // This pool was connected before migration and never advertised schema18.
    let error = sqlx::query("UPDATE mash.machines SET revision=2 WHERE group_id='upgrade'")
        .execute(pool)
        .await
        .unwrap_err();
    assert!(
        database(error)
            .error
            .message
            .contains("writer is superseded")
    );
    let revision: i64 =
        sqlx::query_scalar("SELECT revision FROM mash.machines WHERE group_id='upgrade'")
            .fetch_one(pool)
            .await
            .unwrap();
    assert_eq!(revision, 1);
    store
}

#[tokio::test]
#[ignore = "requires disposable TimescaleDB admin and application owner URLs"]
async fn postgres_hypercore_migration_checks_installation_and_backfills_atomically() {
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
    let name = format!("mash_hypercore_{}", &token().unwrap()[..24]);
    sqlx::query(AssertSqlSafe(format!(
        "CREATE DATABASE {name} OWNER {owner} TEMPLATE template0"
    )))
    .execute(&admin)
    .await
    .unwrap();
    let pool = PgPoolOptions::new()
        .max_connections(4)
        .connect_with(owner_options.clone().database(&name))
        .await
        .unwrap();
    let administrator = PgPoolOptions::new()
        .max_connections(1)
        .connect_with(admin_options.database(&name))
        .await
        .unwrap();
    let mut url = reqwest::Url::parse(&owner_url).unwrap();
    url.set_path(&name);
    let outcome = AssertUnwindSafe(async {
        let error = HistoryStore::open(url.as_str()).await.err().unwrap();
        assert!(error.error.message.contains("requires TimescaleDB"));
        let untouched: bool = sqlx::query_scalar(
            "SELECT to_regnamespace('mash') IS NULL AND to_regclass('public._sqlx_migrations') IS NULL",
        ).fetch_one(&pool).await.unwrap();
        assert!(untouched);
        install(&administrator, owner_options.get_username()).await;
        let previous = Migrator::with_migrations(MIGRATIONS.iter()
            .filter(|migration| migration.version <= 17).cloned().collect());
        migrate(&pool, &previous).await.unwrap();
        sqlx::raw_sql(
            "INSERT INTO mash.machines(group_id,node_id,instance,record_owner)
             VALUES('upgrade','node','instance','owner');
             INSERT INTO mash.chats(group_id,node_id,id,provider)
             VALUES('upgrade','node','chat','codex');
             INSERT INTO mash.messages(group_id,node_id,id,chat_id,ordinal,role,created_at,
                 dialogue_characters,has_dialogue,projection_present)
             SELECT 'upgrade','node','message-'||ordinal,'chat',ordinal,'user',created_at,0,false,false
             FROM (VALUES(0,NULL::bigint),(1,-1),(2,604800001)) AS rows(ordinal,created_at);
             INSERT INTO mash.message_payloads(group_id,node_id,id,content,projection)
             SELECT group_id,node_id,id,''::bytea,''::bytea FROM mash.messages;",
        ).execute(&pool).await.unwrap();
        let mut transaction = pool.begin().await.unwrap();
        sqlx::raw_sql(PROJECTION).execute(&mut *transaction).await.unwrap();
        assert!(sqlx::query("SELECT 1/0").execute(&mut *transaction).await.is_err());
        transaction.rollback().await.unwrap();
        let rolled_back: bool = sqlx::query_scalar(
            "SELECT to_regclass('mash.message_analytics') IS NULL
             AND (SELECT max(version) FROM public._sqlx_migrations)=17
             AND (SELECT count(*) FROM mash.messages)=3
             AND NOT EXISTS(SELECT 1 FROM timescaledb_information.jobs
                            WHERE hypertable_schema='mash' AND hypertable_name='message_analytics')",
        ).fetch_one(&pool).await.unwrap();
        assert!(rolled_back);
        let store = upgrade_after_admitted_writer(&pool, url.as_str()).await;
        let identity = crate::shared::server::Identity {
            group_id: "upgrade".into(), node_id: "node".into(),
            generation: String::new(), dimensions: 384,
        };
        super::hypercore::assert_projection(&store, &identity).await;
        let policies: i64 = sqlx::query_scalar(
            "SELECT count(*) FROM timescaledb_information.jobs
             WHERE hypertable_schema='mash' AND hypertable_name='message_analytics'
               AND proc_name='policy_compression' AND scheduled
               AND config->>'compress_after'='604800000'",
        ).fetch_one(&store.pool).await.unwrap();
        assert_eq!(policies, 1);
        store.pool.close().await;
        assert_reader_privileges(&administrator, url.as_str(), &name).await;
    }).catch_unwind().await;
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
