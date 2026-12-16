//! Read masking and input validation through the production router.
use super::*;
use mash_ingest::{Chat, NormalizedMessage};
use mash_model::{message_context::MessageContext, provider::Provider, role::Role};
use mash_server::test_support::Service as RouterService;
use serde_json::json;

fn chat(messages: Vec<NormalizedMessage>) -> Chat {
    Chat {
        id: "conversation".into(),
        provider: Provider::Codex,
        source: mash_ingest::SourceIdentity::file("fixture"),
        claude_lineage: None,
        origin: mash_ingest::subagent::Origin::default(),
        title_origin: None,
        timestamp_origins: None,
        project: None,
        repository: None,
        title: Some("password=\"rosebud\"".into()),
        created_at: None,
        updated_at: None,
        messages: messages.into(),
    }
}

fn message(id: &str, role: Role, text: String) -> NormalizedMessage {
    NormalizedMessage {
        source: None,
        id: id.into(),
        ordinal: 0,
        context: MessageContext::Root,
        role,
        content: text,
        dialogue_text: None,
        created_at: None,
        attachments: Vec::new(),
        tools: mash_model::tools::Activity::default(),
        origin: mash_model::message_origin::MessageOrigin::Person,
    }
}

fn post(service: &RouterService, route: &str) -> reqwest::RequestBuilder {
    mash_server::test_support::client()
        .post(format!("{}/v1/{route}", service.url))
        .bearer_auth(std::env::var("MASH_TEST_API_TOKEN").unwrap())
}

#[tokio::test]
#[ignore = "requires disposable PostgreSQL/Qdrant"]
async fn http_memory_preserves_nul_text_in_scope_body_evidence_and_receipts() {
    use mash_storage::records;
    let directory = tempfile::tempdir().unwrap();
    let service = RouterService::start(directory.path()).await;
    let quote = "Please preserve café\0東京 exactly.";
    let repository = "repository\0東京";
    let mut history = chat(vec![message("prompt", Role::User, quote.into())]);
    history.repository = Some(repository.into());
    service.seed(&history).await;
    let body = records::Body {
        statement: "Preserve café\0東京".into(),
        rationale: "An explicit\0request".into(),
        review: records::Review::Established,
        details: records::Details::Preference {
            state: records::PreferenceState::Active,
            conditions: vec!["Every\0session".into()],
        },
        effective_at: None,
        recorded_by: "memory\0test".into(),
        icon: None,
    };
    let scope = records::Scope::Repository {
        identity: repository.into(),
    };
    let mutation = records::Mutation {
        operation_id: "remember-nul".into(),
        change: records::Change::Create {
            scope: scope.clone(),
            body: body.clone(),
            evidence: vec![records::Citation {
                message_id: "prompt".into(),
                session_id: None,
                quote: quote.into(),
                purpose: records::EvidenceUse::Endorsement,
                expected_fingerprint: Some(blake3::hash(quote.as_bytes()).to_hex().to_string()),
            }],
            on_duplicate: records::DuplicatePolicy::Report,
        },
    };
    let receipt: records::Receipt = post(&service, "records/mutate")
        .json(&mutation)
        .send()
        .await
        .unwrap()
        .error_for_status()
        .unwrap()
        .json()
        .await
        .unwrap();
    let retry: records::Receipt = post(&service, "records/mutate")
        .json(&mutation)
        .send()
        .await
        .unwrap()
        .error_for_status()
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(
        serde_json::to_value(&receipt).unwrap(),
        serde_json::to_value(retry).unwrap()
    );
    let record: records::Record = post(&service, "record")
        .json(&records::Get {
            id: receipt.record_id.clone(),
            ..Default::default()
        })
        .send()
        .await
        .unwrap()
        .error_for_status()
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(record.scope, scope);
    assert_eq!(record.revisions[0].body, body);
    assert_eq!(record.revisions[0].evidence[0].quote, quote);
    assert!(record.revisions[0].evidence_current);
    let page: records::Page = post(&service, "records")
        .json(&records::List {
            scope: Some(scope),
            query: Some("CAFÉ\0東京".into()),
            ..Default::default()
        })
        .send()
        .await
        .unwrap()
        .error_for_status()
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(page.records.len(), 1);
    assert_eq!(page.records[0].id, receipt.record_id);
    service.cleanup().await;
}

#[tokio::test]
#[ignore = "requires disposable PostgreSQL/Qdrant"]
async fn http_large_tool_content_is_retained_and_public_reads_mask_credentials() {
    const TOKEN: &str = "xapp-1-A1B2C3D4E5-1234567890123-abcdef0123456789abcdef0123456789";
    let directory = tempfile::tempdir().unwrap();
    let service = RouterService::start(directory.path()).await;
    let content = "largepatchcanary\n".repeat(600_000);
    let dialogue = format!("credentialneedle password=\"hunter2\" token = fetch_token(); {TOKEN}");
    let mut tool = message("tool", Role::Tool, content.clone());
    tool.ordinal = 1;
    let mut explicit = message("explicit-tool", Role::Tool, "explicittoolcanary".into());
    explicit.ordinal = 2;
    explicit.dialogue_text = Some("explicittoolcanary".into());
    service
        .seed(&chat(vec![
            message("dialogue", Role::User, dialogue),
            tool,
            explicit,
        ]))
        .await;
    let canonical = service
        .store
        .history()
        .chat_messages(&service.identity, "conversation")
        .await
        .unwrap();
    assert_eq!(canonical.len(), 3);
    assert_eq!(
        blake3::hash(canonical[1].content.as_bytes()),
        blake3::hash(content.as_bytes())
    );
    let window: protocol::HistoryWindow = post(&service, "view")
        .json(&json!({"node_id":"machine","id":"tool","context":0}))
        .send()
        .await
        .unwrap()
        .error_for_status()
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(window.messages.len(), 1);
    assert_eq!(window.messages[0].content, "[REDACTED_SECRET]");
    for (route, input) in [
        (
            "view",
            json!({"node_id":"machine","id":"dialogue","context":0}),
        ),
        (
            "contexts",
            json!({"anchors":[{"node_id":"machine","id":"dialogue","context":0,"content":"search-projection"}]}),
        ),
        ("chats", json!({})),
        (
            "search",
            json!({"query":"credentialneedle","intent":"exact-mention","unit":"messages","exclude_self":false}),
        ),
    ] {
        let body = post(&service, route)
            .json(&input)
            .send()
            .await
            .unwrap()
            .error_for_status()
            .unwrap()
            .text()
            .await
            .unwrap();
        assert!(!body.contains("hunter2") && !body.contains("rosebud") && !body.contains(TOKEN));
        assert!(body.contains("REDACTED_SECRET") || body.contains("*****"));
        if matches!(route, "view" | "contexts") {
            assert!(body.contains("token = fetch_token()"));
        }
    }
    let hidden: protocol::Candidates = post(&service, "search")
        .json(&json!({"query":"largepatchcanary","intent":"exact-mention","unit":"messages","exclude_self":false}))
        .send().await.unwrap().error_for_status().unwrap().json().await.unwrap();
    assert!(hidden.lexical.is_empty());
    let explicit: protocol::Candidates = post(&service, "search")
        .json(&json!({"query":"explicittoolcanary","intent":"exact-mention","unit":"messages","exclude_self":false}))
        .send().await.unwrap().error_for_status().unwrap().json().await.unwrap();
    assert!(explicit.lexical.is_empty());
    let projection: protocol::HistoryWindow = post(&service, "view")
        .json(&json!({"node_id":"machine","id":"explicit-tool","context":0,"content":"search-projection"}))
        .send().await.unwrap().error_for_status().unwrap().json().await.unwrap();
    assert_eq!(projection.messages[0].content, "");
    assert!(
        service
            .store
            .freshness(&service.identity)
            .await
            .unwrap()
            .nodes[0]
            .lexical_current
    );
    service.cleanup().await;
}

#[tokio::test]
#[ignore = "requires disposable PostgreSQL/Qdrant"]
async fn http_vector_policy_validation_precedes_search_and_preserves_history() {
    let directory = tempfile::tempdir().unwrap();
    let service = RouterService::start(directory.path()).await;
    service
        .seed(&chat(vec![message("dialogue", Role::User, "hello".into())]))
        .await;
    let before = service
        .store
        .head_revision(&service.identity)
        .await
        .unwrap();
    for (policy, status) in [
        (
            json!({"algorithm":"hnsw","ef_runtime":0}),
            StatusCode::BAD_REQUEST,
        ),
        (
            json!({"algorithm":"hnsw","ef_runtime":4097}),
            StatusCode::BAD_REQUEST,
        ),
        (
            json!({"algorithm":"exact","ef_runtime":80}),
            StatusCode::UNPROCESSABLE_ENTITY,
        ),
        (
            json!({"algorithm":"unknown"}),
            StatusCode::UNPROCESSABLE_ENTITY,
        ),
    ] {
        let response = post(&service, "search")
            .json(&json!({"query":"hello","vector":vec![1.0;384],"vector_search":policy}))
            .send()
            .await
            .unwrap();
        assert_eq!(response.status(), status);
    }
    let unauthorized = mash_server::test_support::client()
        .post(format!("{}/v1/search", service.url))
        .bearer_auth("invalid")
        .json(&json!({"query":"hello","vector_search":{"algorithm":"hnsw"}}))
        .send()
        .await
        .unwrap();
    assert_eq!(unauthorized.status(), StatusCode::UNAUTHORIZED);
    let exact = post(&service, "search")
        .json(&json!({"query":"hello","intent":"exact-mention","vector_search":{"algorithm":"exact"}}))
        .send().await.unwrap();
    assert_eq!(exact.status(), StatusCode::BAD_REQUEST);
    assert_eq!(
        service
            .store
            .head_revision(&service.identity)
            .await
            .unwrap(),
        before
    );
    assert_eq!(
        service
            .store
            .history()
            .counts(&service.identity)
            .await
            .unwrap()
            .messages,
        1
    );
    service.cleanup().await;
}

#[tokio::test]
#[ignore = "requires disposable PostgreSQL/Qdrant and installed MASH_TEST_MODELS_DIR"]
async fn http_dense_results_preserve_subagent_markers_and_ephemeral_vector_policy() {
    let directory = tempfile::tempdir().unwrap();
    let models = std::path::PathBuf::from(std::env::var_os("MASH_TEST_MODELS_DIR").unwrap());
    let service = RouterService::start_with_models(directory.path(), &models).await;
    let mut child = chat(vec![message(
        "dialogue",
        Role::User,
        "Refactor the history search implementation".into(),
    )]);
    child.origin.subagent = Some(mash_ingest::subagent::Subagent {
        parent_chat_id: Some("parent".into()),
        label: Some("Search refactor".into()),
        role: Some("worker".into()),
        ..Default::default()
    });
    service.seed(&child).await;
    let before = service
        .store
        .head_revision(&service.identity)
        .await
        .unwrap();
    for policy in [
        None,
        Some(json!({"algorithm":"hnsw","ef_runtime":80})),
        Some(json!({"algorithm":"exact"})),
        None,
    ] {
        let mut input = json!({"query":"history search", "vector":vec![1.0;384], "generation":service.identity.generation,"unit":"messages","exclude_self":false});
        if let Some(policy) = policy {
            input["vector_search"] = policy;
        }
        let result: serde_json::Value = post(&service, "search")
            .json(&input)
            .send()
            .await
            .unwrap()
            .error_for_status()
            .unwrap()
            .json()
            .await
            .unwrap();
        let hits = result["semantic"].as_array().unwrap();
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0]["id"], "dialogue");
        assert_eq!(hits[0]["metadata"]["subagent"]["label"], "Search refactor");
        assert_eq!(hits[0]["metadata"]["subagent"]["parent_chat_id"], "parent");
        assert_eq!(
            service
                .store
                .head_revision(&service.identity)
                .await
                .unwrap(),
            before
        );
    }
    service.cleanup().await;
}
