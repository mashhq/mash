use super::super::*;
use futures_util::FutureExt;
use sqlx::{AssertSqlSafe, migrate::Migrator};
use std::panic::AssertUnwindSafe;

#[tokio::test]
#[ignore = "requires disposable PostgreSQL with CREATEDB via MASH_TEST_POSTGRES_URL"]
async fn postgres_history_populated_schema16_upgrades_with_deferred_turn_references() {
    let url = std::env::var("MASH_TEST_POSTGRES_URL").unwrap();
    let options = connection_options(&url).unwrap();
    let admin = PgPoolOptions::new()
        .max_connections(1)
        .connect_with(options.clone())
        .await
        .unwrap();
    let name = format!("mash_migration_{}", &token().unwrap()[..24]);
    sqlx::query(AssertSqlSafe(format!("CREATE DATABASE {name}")))
        .execute(&admin)
        .await
        .unwrap();
    let pool = PgPoolOptions::new()
        .max_connections(1)
        .connect_with(options.database(&name))
        .await
        .unwrap();
    let outcome = AssertUnwindSafe(async {
        let previous = Migrator::with_migrations(
            MIGRATIONS
                .iter()
                .filter(|migration| migration.version <= 16)
                .cloned()
                .collect(),
        );
        migrate(&pool, &previous).await.unwrap();
        sqlx::raw_sql(
            "INSERT INTO mash.machines(group_id,node_id,instance,record_owner)
             VALUES('upgrade','node','instance','owner');
             INSERT INTO mash.chats(group_id,node_id,id,provider)
             VALUES('upgrade','node','chat','codex');
             INSERT INTO mash.turns(group_id,node_id,id,chat_id,revision,boundary,closed)
             VALUES('upgrade','node','turn','chat','revision','start',true);",
        )
        .execute(&pool)
        .await
        .unwrap();
        sqlx::query(
            "INSERT INTO mash.messages(group_id,node_id,id,chat_id,ordinal,role,turn_id,
             content,projection,display_content,display_projection,display_tools)
             VALUES('upgrade','node','message','chat',0,'user','turn',$1,$1,$2,$2,
             '{\"model\":{\"observed\":\"model\"}}')",
        )
        .bind("é\0🙂".as_bytes())
        .bind("é␀🙂")
        .execute(&pool)
        .await
        .unwrap();
        migrate(&pool, &MIGRATIONS).await.unwrap();
        let row: (Vec<u8>, String, i64, String, String) = sqlx::query_as(
            "SELECT content,display_projection,dialogue_characters,model_id,turn_id
             FROM mash.message_details WHERE group_id='upgrade'",
        )
        .fetch_one(&pool)
        .await
        .unwrap();
        assert_eq!(
            row,
            (
                "é\0🙂".as_bytes().to_vec(),
                "é␀🙂".into(),
                3,
                "model".into(),
                "turn".into(),
            )
        );
        let indexes: i64 = sqlx::query_scalar(
            "SELECT count(*) FROM pg_indexes WHERE schemaname='mash'
             AND tablename='messages' AND indexname='messages_turn'",
        )
        .fetch_one(&pool)
        .await
        .unwrap();
        assert_eq!(indexes, 1);
        migrate(&pool, &MIGRATIONS).await.unwrap();
    })
    .catch_unwind()
    .await;
    pool.close().await;
    sqlx::query(AssertSqlSafe(format!("DROP DATABASE {name}")))
        .execute(&admin)
        .await
        .unwrap();
    admin.close().await;
    if let Err(panic) = outcome {
        std::panic::resume_unwind(panic);
    }
}
