use super::tests::fixture;
use sqlx::AssertSqlSafe;

#[tokio::test]
#[ignore = "requires disposable PostgreSQL owner and restricted analytics reader URLs"]
async fn postgres_analytics_compact_metadata_matches_masked_payloads_and_replacements() {
    let (store, identity) = fixture().await;
    let chat = store.chat(&identity, "chat").await.unwrap().unwrap();
    let mut messages = store.chat_messages(&identity, "chat").await.unwrap();
    for (body, model) in [
        (
            "Café\0🙂 ghp_K9nR2xW7bT4qM8vC6zA3sF5uH1jL0dE9pQ2r",
            Some("model"),
        ),
        ("   ", None),
        ("\t", None),
        ("", None),
    ] {
        messages[0].content = body.into();
        messages[0].projection = body.into();
        messages[0].tools.model = crate::tools::ModelAttribution::observed(model);
        let mut transaction = store.write(&identity).await.unwrap();
        crate::history::replace_chat(&mut transaction, &identity, &chat, &messages)
            .await
            .unwrap();
        transaction.commit().await.unwrap();
        let (characters, has_dialogue, recorded_model, matches): (i64, bool, Option<String>, bool) =
            sqlx::query_as("SELECT dialogue_characters,has_dialogue,model_id,dialogue_characters=char_length(display_projection) AND has_dialogue=(btrim(display_projection)<>'') AND model_id IS NOT DISTINCT FROM display_tools->'model'->>'observed' FROM mash.message_details WHERE group_id=$1 AND id='message-0'")
                .bind(&identity.group_id).fetch_one(&store.pool).await.unwrap();
        let safe =
            crate::history::value::analytical(&crate::redaction::Policy::ON.projection(body));
        assert_eq!(characters, i64::try_from(safe.chars().count()).unwrap());
        assert_eq!(has_dialogue, !safe.trim_matches(' ').is_empty());
        assert_eq!(recorded_model.as_deref(), model);
        assert!(matches);
        assert_eq!(
            store.chat_messages(&identity, "chat").await.unwrap()[0].content,
            body
        );
    }
    let mut transaction = store.write(&identity).await.unwrap();
    sqlx::query("DELETE FROM mash.message_payloads WHERE group_id=$1 AND id='message-0'")
        .bind(&identity.group_id)
        .execute(&mut *transaction)
        .await
        .unwrap();
    assert!(
        crate::history::reading::messages(&mut transaction, &identity, "chat")
            .await
            .is_err()
    );
    transaction.rollback().await.unwrap();
    assert_eq!(
        store.chat_messages(&identity, "chat").await.unwrap().len(),
        3
    );
    store.retire(&identity).await.unwrap();
    let remaining: i64 =
        sqlx::query_scalar("SELECT count(*) FROM mash.message_payloads WHERE group_id=$1")
            .bind(&identity.group_id)
            .fetch_one(&store.pool)
            .await
            .unwrap();
    assert_eq!(remaining, 0);
}

#[tokio::test]
#[ignore = "requires disposable PostgreSQL owner and restricted analytics reader URLs"]
async fn postgres_analytics_metadata_migration_backfill_matches_canonical_writer() {
    let (store, identity) = fixture().await;
    let mut transaction = store.write(&identity).await.unwrap();
    sqlx::query("CREATE TEMP TABLE old_messages ON COMMIT DROP AS SELECT * FROM mash.message_details WHERE group_id=$1")
        .bind(&identity.group_id).execute(&mut *transaction).await.unwrap();
    sqlx::query("UPDATE old_messages SET display_projection='é␀🙂',display_tools='{\"model\":{\"observed\":\"recorded\",\"requested\":\"requested\"}}'")
        .execute(&mut *transaction).await.unwrap();
    sqlx::query("CREATE TEMP TABLE compact_messages (LIKE mash.messages) ON COMMIT DROP")
        .execute(&mut *transaction)
        .await
        .unwrap();
    let migration = include_str!("../../../migrations/17_message_payloads.sql");
    let backfill = migration
        .split("INSERT INTO mash.message_metadata")
        .nth(1)
        .unwrap()
        .split(';')
        .next()
        .unwrap();
    let statement = format!(
        "INSERT INTO compact_messages{}",
        backfill.replace("FROM mash.messages", "FROM old_messages")
    );
    sqlx::query(AssertSqlSafe(statement))
        .execute(&mut *transaction)
        .await
        .unwrap();
    let rows: Vec<(i64, bool, String, String)> = sqlx::query_as(
        "SELECT dialogue_characters,has_dialogue,model_id,requested_model_id FROM compact_messages",
    )
    .fetch_all(&mut *transaction)
    .await
    .unwrap();
    assert_eq!(
        rows,
        vec![(3, true, "recorded".into(), "requested".into()); 3]
    );
    transaction.rollback().await.unwrap();
    store.retire(&identity).await.unwrap();
}

#[tokio::test]
#[ignore = "requires disposable PostgreSQL owner and restricted analytics reader URLs"]
async fn postgres_analytics_jit_setting_is_transaction_local() {
    let (store, identity) = fixture().await;
    let owner_timeout: String = sqlx::query_scalar("SHOW statement_timeout")
        .fetch_one(&store.pool)
        .await
        .unwrap();
    assert_eq!(owner_timeout, "30s");
    let mut session = store
        .analytics_session(
            &identity.group_id,
            std::slice::from_ref(&identity.node_id),
            10_000,
        )
        .await
        .unwrap();
    let current: String = sqlx::query_scalar("SHOW jit")
        .fetch_one(session.connection())
        .await
        .unwrap();
    assert_eq!(current, "off");
    sqlx::query("ROLLBACK")
        .execute(session.connection())
        .await
        .unwrap();
    let reset: bool =
        sqlx::query_scalar("SELECT setting=reset_val FROM pg_settings WHERE name='jit'")
            .fetch_one(session.connection())
            .await
            .unwrap();
    assert!(reset);
    session.finish().await.unwrap();
    store.retire(&identity).await.unwrap();
}
