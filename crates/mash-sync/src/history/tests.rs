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

#[tokio::test]
#[ignore = "requires disposable PostgreSQL via MASH_TEST_POSTGRES_URL"]
async fn postgres_history_transactions_scope_and_derive_turns() {
    let url = std::env::var("MASH_TEST_POSTGRES_URL").expect("disposable PostgreSQL URL");
    let store = HistoryStore::open(&url).await.unwrap();
    let group = crate::history::token().unwrap();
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
    let ids = ["prompt".into(), "answer".into(), "missing".into()];
    let facts = store.search_facts(&identity, &ids).await.unwrap();
    assert_eq!(facts.len(), 2);
    assert_eq!(facts["prompt"].chat.chat_id, "chat");
    assert_eq!(
        facts["prompt"].chat.metadata.title.as_deref(),
        Some("A chat")
    );
    assert!(facts["prompt"].turn_id.is_some());
    assert_eq!(facts["prompt"].turn_id, facts["answer"].turn_id);
    assert_eq!(facts["prompt"].fingerprint, facts["answer"].fingerprint);
    assert!(store.search_facts(&other, &ids).await.unwrap().is_empty());
    let catalogue = store.catalog(&identity).await.unwrap();
    assert_eq!(catalogue.len(), 1);
    assert_eq!(catalogue[0].first_message_id.as_deref(), Some("prompt"));
    assert_transcript_windows(&store, &identity, &other).await;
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

async fn assert_transcript_windows(store: &HistoryStore, identity: &Identity, other: &Identity) {
    let page = store.page(identity, "chat", 1, 10).await.unwrap();
    assert_eq!(page.messages.len(), 1);
    let window = page.chat.unwrap();
    assert_eq!(
        (
            window.message_count,
            window.omitted_before,
            window.omitted_after
        ),
        (2, 1, 0)
    );
    let first = store.page(identity, "chat", 0, 1).await.unwrap();
    assert_eq!(first.chat.unwrap().omitted_after, 1);
    let exhausted = store.page(identity, "chat", 2, 10).await.unwrap();
    assert!(exhausted.messages.is_empty());
    let window = exhausted.chat.unwrap();
    assert_eq!(
        (
            window.message_count,
            window.omitted_before,
            window.omitted_after
        ),
        (2, 2, 0)
    );
    assert!(
        store
            .page(other, "chat", 0, 10)
            .await
            .unwrap()
            .chat
            .is_none()
    );
    assert_eq!(
        store
            .view(identity, "prompt", 1, false)
            .await
            .unwrap()
            .messages
            .len(),
        2
    );
    assert!(
        store
            .view(other, "prompt", 1, false)
            .await
            .unwrap()
            .messages
            .is_empty()
    );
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
        group_id: crate::history::token().unwrap(),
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

#[tokio::test]
#[ignore = "requires disposable PostgreSQL via MASH_TEST_POSTGRES_URL"]
#[expect(
    clippy::too_many_lines,
    reason = "one retained evidence fixture exercises content, role, quote and scope independently"
)]
async fn postgres_record_evidence_tracks_canonical_content_quote_and_role() {
    let store = HistoryStore::open(&std::env::var("MASH_TEST_POSTGRES_URL").unwrap())
        .await
        .unwrap();
    let identity = Identity {
        group_id: crate::history::token().unwrap(),
        node_id: "memory".into(),
        generation: String::new(),
        dimensions: 384,
    };
    store.admit(&identity).await.unwrap();
    let original = message("prompt", 0, Role::User);
    let mut transaction = store.write(&identity).await.unwrap();
    replace_chat(
        &mut transaction,
        &identity,
        &chat(),
        std::slice::from_ref(&original),
    )
    .await
    .unwrap();
    let body = crate::records::Body {
        statement: "Remember the prompt".into(),
        rationale: String::new(),
        review: crate::records::Review::Established,
        details: crate::records::Details::Note {
            state: crate::records::NoteState::Active,
        },
        effective_at: None,
        recorded_by: "test".into(),
    };
    sqlx::query("INSERT INTO mash.records(group_id,node_id,id,owner,kind,scope,revision) SELECT group_id,node_id,'record',record_owner,'note',$3,1 FROM mash.machines WHERE group_id=$1 AND node_id=$2")
        .bind(&identity.group_id).bind(&identity.node_id).bind(crate::records::encode(&crate::records::Scope::Personal).unwrap()).execute(&mut *transaction).await.unwrap();
    sqlx::query("INSERT INTO mash.record_revisions(group_id,node_id,record_id,revision,body,recorded_at) VALUES($1,$2,'record',1,$3,1000)")
        .bind(&identity.group_id).bind(&identity.node_id).bind(sqlx::types::Json(body)).execute(&mut *transaction).await.unwrap();
    sqlx::query("INSERT INTO mash.record_evidence(group_id,node_id,record_id,revision,position,chat_id,message_id,fingerprint,quote,purpose,source_role) VALUES($1,$2,'record',1,0,'chat','prompt',$3,'prompt','endorsement','user')")
        .bind(&identity.group_id).bind(&identity.node_id).bind(blake3::hash(original.content.as_bytes()).to_hex().to_string()).execute(&mut *transaction).await.unwrap();
    transaction.commit().await.unwrap();
    let request = crate::records::Get {
        id: "record".into(),
        ..Default::default()
    };
    assert!(
        store
            .get_record(&identity, &request)
            .await
            .unwrap()
            .revisions[0]
            .evidence_current
    );
    let list = store
        .list_records(&identity, &crate::records::List::default())
        .await
        .unwrap();
    assert_eq!(list.records.len(), 1);
    assert_eq!(list.records[0].node_id.as_deref(), Some("memory"));
    let other = Identity {
        group_id: "other-group".into(),
        ..identity.clone()
    };
    assert!(store.get_record(&other, &request).await.is_err());
    let mut role_changed = original.clone();
    role_changed.role = Role::Assistant;
    let mut content_changed = original.clone();
    content_changed.content = "changed content".into();
    for (record, current) in [
        (original.clone(), true),
        (role_changed, false),
        (content_changed, false),
        (original, true),
    ] {
        let mut transaction = store.write(&identity).await.unwrap();
        replace_chat(&mut transaction, &identity, &chat(), &[record])
            .await
            .unwrap();
        transaction.commit().await.unwrap();
        assert_eq!(
            store
                .get_record(&identity, &request)
                .await
                .unwrap()
                .revisions[0]
                .evidence_current,
            current
        );
    }
    sqlx::query("UPDATE mash.record_evidence SET quote='missing quote' WHERE group_id=$1")
        .bind(&identity.group_id)
        .execute(&store.pool)
        .await
        .unwrap();
    assert!(
        !store
            .get_record(&identity, &request)
            .await
            .unwrap()
            .revisions[0]
            .evidence_current
    );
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
        group_id: crate::history::token().unwrap(),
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
