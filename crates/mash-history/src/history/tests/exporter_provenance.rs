//! Provenance survives the history transaction and the schema upgrade.
use super::super::*;
use super::{scratch::Scratch, start_upgrade::urls};
use crate::role::Role;
use mash_model::provenance::{ChatOrigin, Conversation, MessageSource, Participant};

#[tokio::test]
#[ignore = "requires disposable PostgreSQL with CREATEDB via MASH_TEST_POSTGRES_URL"]
#[expect(
    clippy::too_many_lines,
    reason = "one database fixture verifies interrupted upgrade, stale writers and preserved provenance"
)]
async fn postgres_exporter_provenance_upgrades_and_round_trips() {
    let (url, admin) = urls();
    Scratch::run("mash_exporter_provenance", &url, &admin, async |scratch| {
        let earlier = scratch.writer(42, 1).await;
        let migrations = sqlx::migrate::Migrator::with_migrations(
            MIGRATIONS
                .iter()
                .filter(|migration| migration.version <= 42)
                .cloned()
                .collect(),
        );
        migrate(&earlier, &migrations).await.unwrap();
        sqlx::raw_sql(
            "INSERT INTO mash.machines(group_id,node_id,instance,record_owner)
            VALUES('upgrade','node','instance','owner');
            INSERT INTO mash.chats(group_id,node_id,id,provider,title)
            VALUES('upgrade','node','old','codex','old title'::bytea);",
        )
        .execute(&earlier)
        .await
        .unwrap();
        let before = scratch.snapshot().await;
        let mut interrupted = earlier.begin().await.unwrap();
        sqlx::raw_sql(include_str!(
            "../../../migrations/43_exporter_provenance.sql"
        ))
        .execute(&mut *interrupted)
        .await
        .unwrap();
        interrupted.rollback().await.unwrap();
        assert_eq!(scratch.snapshot().await, before);

        let store = HistoryStore::open(&scratch.url).await.unwrap();
        let retained: Vec<u8> = sqlx::query_scalar("SELECT title FROM mash.chats WHERE id='old'")
            .fetch_one(&store.pool)
            .await
            .unwrap();
        assert_eq!(retained, b"old title");
        let stale = sqlx::query("UPDATE mash.chats SET title=title WHERE id='old'")
            .execute(&earlier)
            .await
            .unwrap_err();
        assert_eq!(super::start_upgrade::code(&stale).as_deref(), Some("MSH01"));

        let identity = Identity {
            group_id: "upgrade".into(),
            node_id: "node".into(),
            generation: String::new(),
            dimensions: 384,
        };
        let origin = ChatOrigin {
            platform: "slack".into(),
            conversation: Some(Conversation::Thread),
            workspace_id: None,
            channel_id: Some("C1".into()),
            thread_id: Some("T1".into()),
            continued_from: Some("custom:hermes:older".into()),
        };
        let source = MessageSource {
            participant: Some(Participant {
                id: "U1".into(),
                name: Some("James".into()),
            }),
            source_message_id: Some("M1".into()),
        };
        let mut chat = super::chat();
        chat.delivery = Some(origin.clone());
        let mut message = super::message("prompt", 0, Role::User);
        message.source = Some(source.clone());
        let mut transaction = store.write(&identity).await.unwrap();
        replace_chat(&mut transaction, &identity, &chat, &[message])
            .await
            .unwrap();
        transaction.commit().await.unwrap();
        let stored = store.chat_messages(&identity, &chat.id).await.unwrap();
        assert_eq!(stored[0].source.as_ref(), Some(&source));
        let listed = store
            .chat_metadata(&identity, &chat.id)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(listed.metadata.delivery.as_ref(), Some(&origin));
        let page = store.page(&identity, &chat.id, 0, 10).await.unwrap();
        assert_eq!(page.messages[0].source.as_ref(), Some(&source));
        let fingerprint: String = sqlx::query_scalar(
            "SELECT fingerprint FROM mash.chats WHERE group_id=$1 AND node_id=$2 AND id=$3",
        )
        .bind(&identity.group_id)
        .bind(&identity.node_id)
        .bind(&chat.id)
        .fetch_one(&store.pool)
        .await
        .unwrap();
        chat.delivery.as_mut().unwrap().thread_id = Some("T2".into());
        let mut changed = stored[0].clone();
        changed.source.as_mut().unwrap().source_message_id = Some("M2".into());
        let mut transaction = store.write(&identity).await.unwrap();
        replace_chat(&mut transaction, &identity, &chat, &[changed])
            .await
            .unwrap();
        transaction.commit().await.unwrap();
        let after: String = sqlx::query_scalar(
            "SELECT fingerprint FROM mash.chats WHERE group_id=$1 AND node_id=$2 AND id=$3",
        )
        .bind(&identity.group_id)
        .bind(&identity.node_id)
        .bind(&chat.id)
        .fetch_one(&store.pool)
        .await
        .unwrap();
        assert_eq!(
            after, fingerprint,
            "source facts do not change search inputs"
        );
        earlier.close().await;
        store.pool.close().await;
    })
    .await;
}
