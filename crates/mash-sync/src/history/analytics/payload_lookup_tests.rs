use super::{
    Scalar, Selection, SourceQuery, Text,
    tests::{fixture, query},
};
use crate::{
    history::{HistoryStore, tests::hypercore::compress},
    shared::server::Identity,
};

async fn assert_view_privileges(store: &HistoryStore) {
    let protected: bool = sqlx::query_scalar(
        "SELECT 'security_barrier=true'=ANY(i.reloptions)
             AND 'security_barrier=false'=ANY(o.reloptions)
             AND i.relowner=o.relowner
             AND i.relowner=(SELECT oid FROM pg_roles WHERE rolname=current_user)
         FROM pg_class i,pg_class o
         WHERE i.oid='mash.authorized_message_analytics'::regclass
           AND o.oid='mash_analytics_v1.message_analytics'::regclass",
    )
    .fetch_one(&store.pool)
    .await
    .unwrap();
    assert!(protected);
    let mut reader = store
        .analytics_pool
        .as_ref()
        .unwrap()
        .acquire()
        .await
        .unwrap();
    for sql in [
        "SELECT * FROM mash.authorized_message_analytics",
        "SELECT * FROM mash.message_payloads",
    ] {
        let error = sqlx::query(sql).execute(&mut *reader).await.unwrap_err();
        assert_eq!(
            error.as_database_error().unwrap().code().as_deref(),
            Some("42501")
        );
    }
}

async fn add_tombstoned_payload(store: &HistoryStore, identity: &Identity) {
    let mut chat = store.chat(identity, "chat").await.unwrap().unwrap();
    chat.id = "hidden".into();
    let mut messages = store.chat_messages(identity, "chat").await.unwrap();
    messages[0].id = "hidden-message".into();
    messages[0].chat_id.clone_from(&chat.id);
    messages[0].content = "invalid".into();
    let mut writer = store.write(identity).await.unwrap();
    crate::history::replace_chat(&mut writer, identity, &chat, &messages)
        .await
        .unwrap();
    sqlx::query("INSERT INTO mash.tombstones(group_id,node_id,provider,chat_id,forgotten_at) VALUES($1,$2,'opencode','hidden',0)")
        .bind(&identity.group_id).bind(&identity.node_id)
        .execute(&mut *writer).await.unwrap();
    writer.commit().await.unwrap();
}

#[tokio::test]
#[ignore = "requires disposable TimescaleDB owner and restricted analytics reader URLs"]
async fn postgres_analytics_payload_lookups_preserve_masks_and_missing_rows() {
    let (store, identity) = fixture().await;
    let chat = store.chat(&identity, "chat").await.unwrap().unwrap();
    let mut messages = store.chat_messages(&identity, "chat").await.unwrap();
    messages[0].content = "body\0 ghp_K9nR2xW7bT4qM8vC6zA3sF5uH1jL0dE9pQ2r".into();
    messages[0].projection = "dialogue\0 ghp_K9nR2xW7bT4qM8vC6zA3sF5uH1jL0dE9pQ2r".into();
    let mut writer = store.write(&identity).await.unwrap();
    crate::history::replace_chat(&mut writer, &identity, &chat, &messages)
        .await
        .unwrap();
    writer.commit().await.unwrap();
    let mut connection = store.pool.acquire().await.unwrap();
    compress(&mut connection, &identity).await;
    drop(connection);
    let allowed = [identity.node_id.clone()];
    let safe_content =
        crate::history::value::analytical(&crate::redaction::Policy::ON.text(&messages[0].content));
    let safe_dialogue = crate::history::value::analytical(
        &crate::redaction::Policy::ON.projection(&messages[0].projection),
    );
    let request = query("SELECT content,dialogue_text FROM messages WHERE id='message-0'");
    let result = store.analyze(&identity, &allowed, &request).await.unwrap();
    assert_eq!(
        result.rows,
        vec![vec![
            Scalar::Text(safe_content.clone()),
            Scalar::Text(safe_dialogue.clone())
        ]]
    );
    let dataset = store
        .analytics_source(&identity, &allowed, &SourceQuery::default())
        .await
        .unwrap();
    assert_eq!(dataset.messages[0].content, safe_content);
    assert_eq!(
        dataset.messages[0].dialogue_text,
        Some(safe_dialogue.clone())
    );
    let dialogue = SourceQuery {
        selection: Some(Selection {
            text: Some(Text::Dialogue),
            ..Default::default()
        }),
        ..Default::default()
    };
    let dataset = store
        .analytics_source(&identity, &allowed, &dialogue)
        .await
        .unwrap();
    assert_eq!(dataset.messages[0].content, safe_dialogue);
    assert!(dataset.messages[0].dialogue_text.is_none());

    // An owner-only fixture fault leaves metadata present without its payload.
    sqlx::query(
        "DELETE FROM mash.message_payloads WHERE group_id=$1 AND node_id=$2 AND id='message-0'",
    )
    .bind(&identity.group_id)
    .bind(&identity.node_id)
    .execute(&store.pool)
    .await
    .unwrap();
    let missing = store.analyze(&identity, &allowed, &request).await.unwrap();
    assert_eq!(missing.rows, vec![vec![Scalar::Null, Scalar::Null]]);
    let count = store
        .analyze(&identity, &allowed, &query("SELECT count(*) FROM messages"))
        .await
        .unwrap();
    assert_eq!(count.rows, vec![vec![Scalar::Integer(3)]]);
    assert!(
        store
            .analytics_source(&identity, &allowed, &SourceQuery::default())
            .await
            .is_err()
    );
    let selected = store
        .analytics_source(&identity, &allowed, &dialogue)
        .await
        .unwrap();
    assert_eq!(selected.messages.len(), 2);
    assert!(
        selected
            .messages
            .iter()
            .all(|message| message.id != "message-0")
    );
    store.retire(&identity).await.unwrap();
}

#[tokio::test]
#[ignore = "requires disposable TimescaleDB owner and restricted analytics reader URLs"]
async fn postgres_analytics_payload_lookups_enforce_scope_before_content_predicates() {
    let (store, identity) = fixture().await;
    assert_view_privileges(&store).await;
    let peer = Identity {
        node_id: "peer".into(),
        ..identity.clone()
    };
    let foreign = Identity {
        group_id: crate::history::token().unwrap(),
        ..identity.clone()
    };
    let chat = store.chat(&identity, "chat").await.unwrap().unwrap();
    let mut messages = store.chat_messages(&identity, "chat").await.unwrap();
    messages.truncate(1);
    for (target, body) in [(&identity, "11"), (&peer, "invalid"), (&foreign, "invalid")] {
        store.admit(target).await.unwrap();
        messages[0].content = body.into();
        messages[0].projection = body.into();
        let mut writer = store.write(target).await.unwrap();
        crate::history::replace_chat(&mut writer, target, &chat, &messages)
            .await
            .unwrap();
        writer.commit().await.unwrap();
    }
    add_tombstoned_payload(&store, &identity).await;
    let mut connection = store.pool.acquire().await.unwrap();
    compress(&mut connection, &identity).await;
    drop(connection);
    let allowed = [identity.node_id.clone()];
    let sql = "SELECT sum(content::integer)::bigint FROM mash_analytics_v1.message_analytics";
    let mut session = store
        .analytics_session(&identity.group_id, &allowed, 10_000)
        .await
        .unwrap();
    let sum: i64 = sqlx::query_scalar(sql)
        .fetch_one(session.connection())
        .await
        .unwrap();
    assert_eq!(sum, 11);
    let matching: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM mash_analytics_v1.message_analytics WHERE content::bigint=11",
    )
    .fetch_one(session.connection())
    .await
    .unwrap();
    assert_eq!(matching, 1);
    session.finish().await.unwrap();
    let mut connection = store
        .analytics_pool
        .as_ref()
        .unwrap()
        .acquire()
        .await
        .unwrap();
    let count_sql = "SELECT count(content) FROM mash_analytics_v1.message_analytics";
    let absent: i64 = sqlx::query_scalar(count_sql)
        .fetch_one(&mut *connection)
        .await
        .unwrap();
    assert_eq!(absent, 0);
    drop(connection);
    let mut session = store
        .analytics_session(&identity.group_id, &allowed, 100)
        .await
        .unwrap();
    let before: i64 = sqlx::query_scalar(count_sql)
        .fetch_one(session.connection())
        .await
        .unwrap();
    assert_eq!(before, 1);
    tokio::time::sleep(std::time::Duration::from_millis(150)).await;
    let expired: i64 = sqlx::query_scalar(count_sql)
        .fetch_one(session.connection())
        .await
        .unwrap();
    assert_eq!(expired, 0);
    session.finish().await.unwrap();
    for target in [&identity, &peer, &foreign] {
        store.retire(target).await.unwrap();
    }
}
