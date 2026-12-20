use super::super::*;
use super::{
    scratch::Scratch,
    start_upgrade::{code, urls},
};

#[tokio::test]
#[ignore = "requires disposable PostgreSQL with CREATEDB via MASH_TEST_POSTGRES_URL"]
async fn postgres_message_body_upgrade_preserves_existing_payloads_without_rewriting() {
    let (url, admin) = urls();
    Scratch::run("mash_message_body_upgrade", &url, &admin, async |scratch| {
        let earlier = scratch.writer(59, 1).await;
        let migrations = sqlx::migrate::Migrator::with_migrations(
            MIGRATIONS.iter().filter(|migration| migration.version <= 59).cloned().collect(),
        );
        migrate(&earlier, &migrations).await.unwrap();
        sqlx::raw_sql(
            "INSERT INTO mash.machines(group_id,node_id,instance,record_owner)
                 VALUES('upgrade','node','instance','owner');
             INSERT INTO mash.chats(group_id,node_id,id,provider)
                 VALUES('upgrade','node','chat','codex');
             INSERT INTO mash.messages(group_id,node_id,id,chat_id,ordinal,role,
                                       dialogue_characters,has_dialogue,projection_present)
                 VALUES('upgrade','node','prompt','chat',0,'user',0,false,true);
             INSERT INTO mash.message_payloads(group_id,node_id,id,content,projection,
                                                display_content,display_projection)
                 VALUES('upgrade','node','prompt',decode('610062','hex'),'b'::bytea,'masked','');",
        )
        .execute(&earlier)
        .await
        .unwrap();
        let row_identity = "SELECT (xmin::text,ctid::text)::text FROM mash.message_payloads";
        let before: String = sqlx::query_scalar(row_identity).fetch_one(&earlier).await.unwrap();

        let schema = scratch.snapshot().await;
        let mut interrupted = earlier.begin().await.unwrap();
        sqlx::raw_sql(include_str!("../../../migrations/60_message_body_aliases.sql"))
            .execute(&mut *interrupted)
            .await
            .unwrap();
        interrupted.rollback().await.unwrap();
        assert_eq!(scratch.snapshot().await, schema);

        let store = HistoryStore::open(&scratch.url).await.unwrap();
        let after: String = sqlx::query_scalar(row_identity).fetch_one(&store.pool).await.unwrap();
        assert_eq!(before, after);
        let values: (Vec<u8>, Vec<u8>, String, String) = sqlx::query_as(
            "SELECT content,projection,display_content,display_projection FROM mash.message_details",
        )
        .fetch_one(&store.pool)
        .await
        .unwrap();
        assert_eq!(values, (b"a\0b".to_vec(), b"b".to_vec(), "masked".into(), String::new()));
        let refused = sqlx::query("UPDATE mash.messages SET role=role")
            .execute(&earlier)
            .await
            .unwrap_err();
        assert_eq!(code(&refused).as_deref(), Some("MSH01"));
        earlier.close().await;
        store.pool.close().await;
    })
    .await;
}
