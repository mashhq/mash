use super::*;
use crate::role::Role;

const REASON: &str = "Use Qdrant because it supports both query modes.";
const LINK: &str = "https://github.com/example/atlas/pull/42";

fn message(
    id: &str,
    ordinal: i64,
    at: i64,
    role: Role,
    content: impl Into<String>,
) -> crate::ingest::NormalizedMessage {
    crate::ingest::NormalizedMessage {
        source: None,
        id: id.into(),
        ordinal,
        context: crate::message_context::MessageContext::Linear,
        role,
        content: content.into(),
        dialogue_text: None,
        created_at: Some(at),
        attachments: vec![],
        tools: crate::tools::Activity::default(),
        origin: mash_model::message_origin::MessageOrigin::Person,
    }
}

async fn seed(
    backend: &mash_server::test_support::Service,
    id: &str,
    repo: &str,
    messages: Vec<crate::ingest::NormalizedMessage>,
) {
    backend
        .seed(&crate::ingest::Chat {
            id: id.into(),
            provider: Provider::Codex,
            source: crate::ingest::SourceIdentity::file(id),
            claude_lineage: None,
            origin: mash_ingest::subagent::Origin::default(),
            title_origin: None,
            timestamp_origins: None,
            project: Some(format!("/work/{repo}")),
            repository: Some(format!("https://github.com/example/{repo}")),
            title: Some(id.into()),
            created_at: messages.first().and_then(|message| message.created_at),
            updated_at: messages.last().and_then(|message| message.created_at),
            messages: messages.into(),
        })
        .await;
}

async fn seed_trace(backend: &mash_server::test_support::Service) {
    seed(
        backend,
        "choice",
        "atlas",
        vec![
            message(
                "before",
                0,
                1000,
                Role::User,
                "An older PR: https://github.com/example/atlas/pull/41",
            ),
            message("anchor", 1, 2000, Role::User, REASON),
            message("same-time", 2, 2000, Role::Assistant, format!("See {LINK}")),
            message(
                "later",
                3,
                3000,
                Role::Assistant,
                "Also see https://github.com/example/atlas/issues/5",
            ),
        ],
    )
    .await;
    seed(
        backend,
        "follow-up",
        "atlas",
        vec![message(
            "follow-up-link",
            0,
            2500,
            Role::Assistant,
            format!("Reviewed {LINK}"),
        )],
    )
    .await;
    seed(
        backend,
        "different-project",
        "globe",
        vec![message(
            "other-link",
            0,
            2500,
            Role::Assistant,
            format!("Only mentioned {LINK}"),
        )],
    )
    .await;
}

#[tokio::test]
async fn decisions_and_changes_chain_citations_and_keep_scope_and_order() {
    let root = tempfile::tempdir().unwrap();
    let backend = mash_server::test_support::Service::start(root.path()).await;
    seed_trace(&backend).await;
    let config = root.path().join("config.toml");
    std::fs::write(&config, backend.configuration()).unwrap();
    let server = Mash {
        paths: Arc::new(Paths {
            config: Some(config),
            models_dir: None,
        }),
        gate: Arc::default(),
        runtime: None,
        model_work: Arc::new(tokio::sync::Semaphore::new(0)),
    };
    let (server_io, client_io) = tokio::io::duplex(128 * 1024);
    let serving = tokio::spawn(async move { server.serve(server_io).await.unwrap() });
    let client = ().serve(client_io).await.unwrap();
    let service = serving.await.unwrap();
    let call = |name: &'static str, args: serde_json::Value| {
        let client = &client;
        async move {
            let reply = client
                .call_tool(
                    CallToolRequestParams::new(name)
                        .with_arguments(args.as_object().unwrap().clone()),
                )
                .await
                .unwrap();
            assert_ne!(reply.is_error, Some(true), "{name}: {reply:?}");
            reply.structured_content.unwrap()
        }
    };
    call(
        "record",
        json!({
            "operation_id":"evidence-tool-decision", "action":"create",
            "scope":{"kind":"chat","id":"choice"}, "statement":"Use Qdrant",
            "rationale":"It supports both query modes.", "review":"established",
            "recorded_by":"test agent", "kind":"decision", "state":"accepted",
            "evidence":[{"message_id":"anchor","quote":REASON,"purpose":"endorsement"}],
        }),
    )
    .await;
    let selection = json!({"chat":{"chat_id":"choice","node":"machine"},"subject":"query modes"});
    let decision = call("decision_history", selection.clone()).await;
    let items = decision["decisions"].as_array().unwrap();
    assert_eq!(items.len(), 1, "{decision}");
    assert_eq!(items[0]["basis"], "saved_decision");
    assert_eq!(items[0]["rationale"], "It supports both query modes.");
    let anchor = items[0]["lookup"]["view"].clone();
    assert_eq!(anchor, json!({"id":"anchor","shared":"machine"}));
    let mut before_save = selection;
    before_save["before_ms"] = json!(4000);
    assert_eq!(
        call("decision_history", before_save).await["decisions"],
        json!([])
    );

    let traced = call("trace_change", json!({"anchor":anchor,"before_ms":3000})).await;
    let items = traced["changes"].as_array().unwrap();
    assert_eq!(items.len(), 1, "{traced}");
    assert_eq!(items[0]["lookup"]["view"]["id"], "same-time");
    assert_eq!(items[0]["relation"], "mentioned");
    let project = call(
        "trace_change",
        json!({
            "anchor":anchor, "project":"github.com/example/atlas",
            "artifact":{"kind":"pull_request","key":LINK},
        }),
    )
    .await;
    let items = project["changes"].as_array().unwrap();
    assert_eq!(items.len(), 2, "{project}");
    assert_eq!(items[0]["lookup"]["view"]["id"], "same-time");
    assert_eq!(items[1]["lookup"]["view"]["id"], "follow-up-link");
    assert_eq!(items[1]["same_chat"], false);
    client.cancel().await.unwrap();
    service.cancel().await.unwrap();
    backend.cleanup().await;
}
