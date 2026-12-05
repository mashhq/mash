use super::*;
use crate::shared::protocol::{ChatRecord, MessageRecord};
use crate::{message_context::MessageContext, provider::Provider, role::Role, tools::Activity};

#[tokio::test]
#[ignore = "requires disposable PostgreSQL owned by mash via MASH_TEST_SCHEMA_OWNER_URL"]
async fn postgres_history_reopen_keeps_migration_ledger_in_public() {
    let url = std::env::var("MASH_TEST_SCHEMA_OWNER_URL").unwrap();
    let store = HistoryStore::open(&url).await.unwrap();
    let owner: String = sqlx::query_scalar("SELECT current_user::text")
        .fetch_one(&store.pool)
        .await
        .unwrap();
    assert_eq!(owner, "mash");
    let identity = crate::shared::server::Identity {
        group_id: token().unwrap(),
        node_id: "reopen".into(),
        generation: String::new(),
        dimensions: 384,
    };
    store.admit(&identity).await.unwrap();
    let mut transaction = store.write(&identity).await.unwrap();
    replace_chat(
        &mut transaction,
        &identity,
        &chat(),
        &[message("retained", 0, Role::User)],
    )
    .await
    .unwrap();
    transaction.commit().await.unwrap();
    store.pool.close().await;
    let reopened = HistoryStore::open(&url).await.unwrap();
    assert_eq!(
        reopened
            .chat_messages(&identity, "chat")
            .await
            .unwrap()
            .len(),
        1
    );
    let ledgers: (bool, bool) = sqlx::query_as(
        "SELECT to_regclass('public._sqlx_migrations') IS NOT NULL,
                to_regclass('mash._sqlx_migrations') IS NOT NULL",
    )
    .fetch_one(&reopened.pool)
    .await
    .unwrap();
    assert_eq!(ledgers, (true, false));
    reopened.retire(&identity).await.unwrap();
}

#[test]
fn history_configuration_honors_explicit_transport_and_masks_errors() {
    let remote = connection_options("postgresql://mash:secret@example.invalid/mash").unwrap();
    assert!(matches!(remote.get_ssl_mode(), PgSslMode::VerifyFull));
    let private =
        connection_options("postgresql://mash:secret@postgres/mash?sslmode=disable").unwrap();
    assert!(matches!(private.get_ssl_mode(), PgSslMode::Disable));
    let local = connection_options("postgresql://mash:secret@127.0.0.1/mash").unwrap();
    assert!(matches!(local.get_ssl_mode(), PgSslMode::Disable));
    let error = connection_options(
        "postgresql://mash:never-print-this@example.invalid/mash?sslmode=invalid",
    )
    .unwrap_err();
    assert_eq!(error.error.kind, ErrorKind::Configuration);
    assert!(
        !serde_json::to_string(&error)
            .unwrap()
            .contains("never-print-this")
    );
}

pub(super) fn chat() -> ChatRecord {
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

pub(super) fn message(id: &str, ordinal: i64, role: Role) -> MessageRecord {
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

mod transcript;
