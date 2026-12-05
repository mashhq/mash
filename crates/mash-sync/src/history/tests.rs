use super::*;
use crate::shared::protocol::{ChatRecord, MessageRecord};
use crate::{message_context::MessageContext, provider::Provider, role::Role, tools::Activity};

#[tokio::test]
async fn history_configuration_rejects_plaintext_remote() {
    let result = HistoryStore::open(
        "postgresql://mash:never-print-this@example.invalid/mash?sslmode=disable",
    )
    .await;
    let Err(error) = result else {
        panic!("remote plaintext database accepted");
    };
    assert_eq!(error.error.kind, ErrorKind::Configuration);
    assert!(
        !serde_json::to_string(&error)
            .unwrap()
            .contains("never-print-this")
    );
}

fn chat() -> ChatRecord {
    ChatRecord {
        id: "chat".into(),
        provider: Provider::Codex,
        title: Some("A chat".into()),
        project: None,
        repository: None,
        created_at: Some(1000),
        updated_at: Some(2000),
        enrichment: None,
        subagent: None,
    }
}

fn message(id: &str, ordinal: i64, role: Role) -> MessageRecord {
    MessageRecord {
        id: id.into(),
        chat_id: "chat".into(),
        ordinal,
        role,
        content: format!("content {id}"),
        projection: format!("content {id}"),
        created_at: Some(1000 + ordinal * 1000),
        context: MessageContext::Linear,
        attachments: Vec::new(),
        tools: Activity::default(),
        generation: None,
        vector: None,
    }
}

#[tokio::test]
#[ignore = "requires disposable PostgreSQL via MASH_TEST_POSTGRES_URL"]
async fn postgres_history_transactions_scope_and_derive_turns() {
    let url = std::env::var("MASH_TEST_POSTGRES_URL").expect("disposable PostgreSQL URL");
    let store = HistoryStore::open(&url).await.unwrap();
    let group = crate::shared::silver_store::token().unwrap();
    let identity = Identity {
        group_id: group,
        node_id: "one".into(),
        generation: String::new(),
        dimensions: 384,
    };
    let other = Identity {
        node_id: "two".into(),
        ..identity.clone()
    };
    store.admit(&identity).await.unwrap();
    store.admit(&other).await.unwrap();
    let messages = vec![
        message("prompt", 0, Role::User),
        message("answer", 1, Role::Assistant),
    ];
    let mut transaction = store.write(&identity).await.unwrap();
    writing::replace_chat(&mut transaction, &identity, &chat(), &messages)
        .await
        .unwrap();
    transaction.commit().await.unwrap();
    assert_eq!(store.counts(&identity).await.unwrap().messages, 2);
    assert_eq!(store.counts(&other).await.unwrap().messages, 0);
    let catalogue = store.catalog(&identity).await.unwrap();
    assert_eq!(catalogue.len(), 1);
    assert_eq!(catalogue[0].first_message_id.as_deref(), Some("prompt"));
    assert_eq!(store.page(&identity, "chat", 1, 10).await.unwrap().len(), 1);
    assert_eq!(
        store
            .view(&identity, "prompt", 1, false)
            .await
            .unwrap()
            .len(),
        2
    );
    assert!(
        store
            .view(&other, "prompt", 1, false)
            .await
            .unwrap()
            .is_empty()
    );
    assert_eq!(
        store.chat_messages(&identity, "chat").await.unwrap()[0].content,
        "content prompt"
    );
    let turns: i64 =
        sqlx::query_scalar("SELECT count(*) FROM mash.turns WHERE group_id=$1 AND node_id=$2")
            .bind(&identity.group_id)
            .bind(&identity.node_id)
            .fetch_one(&store.pool)
            .await
            .unwrap();
    assert_eq!(turns, 1);
    let mut transaction = store.write(&identity).await.unwrap();
    let mut invalid = message("orphan", 0, Role::User);
    invalid.context = MessageContext::Parent {
        id: "missing".into(),
    };
    assert!(
        writing::replace_chat(&mut transaction, &identity, &chat(), &[invalid])
            .await
            .is_err()
    );
    transaction.rollback().await.unwrap();
    assert_eq!(store.counts(&identity).await.unwrap().messages, 2);
    store.retire(&identity).await.unwrap();
    assert_eq!(store.counts(&identity).await.unwrap().messages, 0);
    sqlx::query("DELETE FROM mash.machines WHERE group_id=$1")
        .bind(&identity.group_id)
        .execute(&store.pool)
        .await
        .unwrap();
}

#[tokio::test]
#[ignore = "requires disposable PostgreSQL via MASH_TEST_POSTGRES_URL"]
async fn postgres_history_tool_activity_preserves_branches_and_exact_durations() {
    let url = std::env::var("MASH_TEST_POSTGRES_URL").expect("disposable PostgreSQL URL");
    let store = HistoryStore::open(&url).await.unwrap();
    let identity = Identity {
        group_id: crate::shared::silver_store::token().unwrap(),
        node_id: "tools".into(),
        generation: String::new(),
        dimensions: 384,
    };
    store.admit(&identity).await.unwrap();
    let mut messages = vec![message("root", 0, Role::User)];
    let maximum_duration = u64::try_from(i64::MAX).unwrap();
    for (suffix, ordinal, duration) in [("a", 1, 0), ("b", 3, maximum_duration)] {
        let mut call = message(&format!("call-{suffix}"), ordinal, Role::Assistant);
        call.context = MessageContext::Parent { id: "root".into() };
        call.tools = Activity::call(Some("shell"), Some("reused-call-id"), None);
        let mut result = message(&format!("result-{suffix}"), ordinal + 1, Role::Tool);
        result.context = MessageContext::Parent {
            id: call.id.clone(),
        };
        result.tools = Activity::result(Some("reused-call-id"), Some(false));
        result.tools.tool_results[0].execution = Some(crate::tools::Execution::provider(
            Some("completed".into()),
            Some(duration),
        ));
        messages.extend([call, result]);
    }
    let mut transaction = store.write(&identity).await.unwrap();
    writing::replace_chat(&mut transaction, &identity, &chat(), &messages)
        .await
        .unwrap();
    transaction.commit().await.unwrap();
    let rows: Vec<(String, String, String, String, String)> = sqlx::query_as(
        "SELECT call_message_id,result_message_id,duration_ms::text,pairing_status,duration_status
         FROM mash.tool_activity WHERE group_id=$1 AND node_id=$2 ORDER BY call_message_id",
    )
    .bind(&identity.group_id)
    .bind(&identity.node_id)
    .fetch_all(&store.pool)
    .await
    .unwrap();
    assert_eq!(
        rows,
        vec![
            (
                "call-a".into(),
                "result-a".into(),
                "0".into(),
                "paired".into(),
                "measured".into()
            ),
            (
                "call-b".into(),
                "result-b".into(),
                maximum_duration.to_string(),
                "paired".into(),
                "measured".into()
            ),
        ]
    );
    let mut transaction = store.write(&identity).await.unwrap();
    writing::replace_chat(&mut transaction, &identity, &chat(), &messages[..1])
        .await
        .unwrap();
    transaction.rollback().await.unwrap();
    let retained: i64 =
        sqlx::query_scalar("SELECT count(*) FROM mash.tool_activity WHERE group_id=$1")
            .bind(&identity.group_id)
            .fetch_one(&store.pool)
            .await
            .unwrap();
    assert_eq!(retained, 2);
    let mut transaction = store.write(&identity).await.unwrap();
    writing::replace_chat(&mut transaction, &identity, &chat(), &messages[..1])
        .await
        .unwrap();
    transaction.commit().await.unwrap();
    let retained: i64 =
        sqlx::query_scalar("SELECT count(*) FROM mash.tool_activity WHERE group_id=$1")
            .bind(&identity.group_id)
            .fetch_one(&store.pool)
            .await
            .unwrap();
    assert_eq!(retained, 0);
    sqlx::query("DELETE FROM mash.machines WHERE group_id=$1")
        .bind(&identity.group_id)
        .execute(&store.pool)
        .await
        .unwrap();
}

#[tokio::test]
#[ignore = "requires disposable PostgreSQL via MASH_TEST_POSTGRES_URL"]
async fn postgres_history_safe_columns_preserve_model_attribution() {
    let store = HistoryStore::open(
        &std::env::var("MASH_TEST_POSTGRES_URL").expect("disposable PostgreSQL URL"),
    )
    .await
    .unwrap();
    let identity = Identity {
        group_id: crate::shared::silver_store::token().unwrap(),
        node_id: "machine".into(),
        generation: String::new(),
        dimensions: 384,
    };
    store.admit(&identity).await.unwrap();
    let mut message = message("answer", 0, Role::Assistant);
    message.content = "Use this token: ghp_K9nR2xW7bT4qM8vC6zA3sF5uH1jL0dE9pQ2r".into();
    message.projection.clone_from(&message.content);
    message.tools.model = crate::tools::ModelAttribution::observed(Some("example-model"));
    let mut transaction = store.write(&identity).await.unwrap();
    replace_chat(&mut transaction, &identity, &chat(), &[message.clone()])
        .await
        .unwrap();
    transaction.commit().await.unwrap();
    let (content, display, model): (String, String, String) = sqlx::query_as("SELECT content,display_content,display_tools->'model'->>'observed' FROM mash.messages WHERE group_id=$1 AND node_id=$2")
        .bind(&identity.group_id).bind(&identity.node_id).fetch_one(&store.pool).await.unwrap();
    assert_eq!(content, message.content);
    assert_eq!(display, crate::redaction::Policy::ON.text(&message.content));
    assert!(!display.contains("ghp_K9nR2xW7bT4qM8vC6zA3sF5uH1jL0dE9pQ2r"));
    assert_eq!(model, "example-model");
    assert_eq!(
        store.chat_messages(&identity, "chat").await.unwrap()[0]
            .tools
            .model,
        message.tools.model
    );
    sqlx::query("DELETE FROM mash.machines WHERE group_id=$1")
        .bind(&identity.group_id)
        .execute(&store.pool)
        .await
        .unwrap();
}
