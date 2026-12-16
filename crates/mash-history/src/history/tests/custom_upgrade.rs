//! Custom-agent admission changes no retained history, including on interruption.
use super::super::*;
use super::{
    scratch::Scratch,
    start_upgrade::{code, urls},
};

const ROWS: &str = "SELECT jsonb_build_object(
    'chats',(SELECT jsonb_agg(to_jsonb(c) - 'delivery' - 'sessions_version' - 'spans_version' - 'programs_version' ORDER BY id) FROM mash.chats c),
    'messages',(SELECT jsonb_agg(to_jsonb(m) ORDER BY id) FROM mash.messages m),
    'payloads',(SELECT jsonb_agg(to_jsonb(p) - 'source' ORDER BY id) FROM mash.message_payloads p))";

#[tokio::test]
#[ignore = "requires disposable PostgreSQL with CREATEDB via MASH_TEST_POSTGRES_URL"]
async fn postgres_custom_schema_42_keeps_history_and_rolls_back_its_guard_on_interruption() {
    let (url, admin) = urls();
    Scratch::run("mash_custom_upgrade", &url, &admin, async |scratch| {
        let earlier = scratch.writer(41, 1).await;
        let migrations = sqlx::migrate::Migrator::with_migrations(MIGRATIONS.iter()
            .filter(|migration| migration.version <= 41).cloned().collect());
        migrate(&earlier, &migrations).await.unwrap();
        sqlx::raw_sql("INSERT INTO mash.machines(group_id,node_id,instance,record_owner)
            VALUES('upgrade','node','instance','owner');
            INSERT INTO mash.chats(group_id,node_id,id,provider,title,display_title,created_at,updated_at,references_version)
            VALUES('upgrade','node','chat','codex','A chat'::bytea,'A chat',1000,2000,1);
            INSERT INTO mash.messages(group_id,node_id,id,chat_id,ordinal,role,context_parent,
                created_at,content_fingerprint,dialogue_characters,has_dialogue,projection_present)
            VALUES('upgrade','node','prompt','chat',0,'user','',1000,'f0',5,true,true);
            INSERT INTO mash.message_payloads(group_id,node_id,id,content,projection)
            VALUES('upgrade','node','prompt','hello'::bytea,'hello'::bytea);")
            .execute(&earlier).await.unwrap();
        let before = scratch.snapshot().await;
        let rows: serde_json::Value = sqlx::query_scalar(ROWS).fetch_one(&earlier).await.unwrap();
        let mut interrupted = earlier.begin().await.unwrap();
        sqlx::raw_sql(include_str!("../../../migrations/42_custom_agents.sql"))
            .execute(&mut *interrupted).await.unwrap();
        interrupted.rollback().await.unwrap();
        assert_eq!(scratch.snapshot().await, before);
        sqlx::query("UPDATE mash.chats SET title=title WHERE group_id='upgrade'")
            .execute(&earlier).await.unwrap();

        let store = HistoryStore::open(&scratch.url).await.unwrap();
        let retained: serde_json::Value = sqlx::query_scalar(ROWS).fetch_one(&store.pool).await.unwrap();
        assert_eq!(retained, rows);
        let refused = sqlx::query("UPDATE mash.chats SET title=title WHERE group_id='upgrade'")
            .execute(&earlier).await.unwrap_err();
        assert_eq!(code(&refused).as_deref(), Some("MSH01"));
        sqlx::query("INSERT INTO mash.chats(group_id,node_id,id,provider)
            VALUES('upgrade','node','custom:reference:new','custom')")
            .execute(&store.pool).await.unwrap();
        earlier.close().await;
        store.pool.close().await;
    }).await;
}
