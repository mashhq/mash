use super::*;

#[tokio::test]
#[ignore = "requires installed MASH_TEST_MODELS_DIR and disposable Qdrant REST/gRPC endpoints"]
#[expect(
    clippy::too_many_lines,
    reason = "keep the MCP index/discovery/search journey and owned-backend cleanup together"
)]
async fn real_models_thread_discovery_and_scoped_messages() {
    let models = std::path::PathBuf::from(std::env::var_os("MASH_TEST_MODELS_DIR").unwrap());
    let directory = tempfile::tempdir().unwrap();
    let backend =
        mash_server::test_support::Service::start_with_models(directory.path(), &models).await;
    let root = directory.path().join("claude");
    std::fs::create_dir(&root).unwrap();
    for id in ["selected", "excluded"] {
        std::fs::write(root.join(format!("{id}.jsonl")), format!("{{\"type\":\"user\",\"sessionId\":\"{id}\",\"uuid\":\"message\",\"message\":{{\"role\":\"user\",\"content\":\"repair authentication credentials\"}}}}\n")).unwrap();
    }
    let config = directory.path().join("config.toml");
    std::fs::write(
        &config,
        format!(
            "{}\n[providers.claude-code]\nroots = ['{}']\n[views.query]\nunit = 'messages'\nlimit = 1\n",
            backend.configuration().replace("providers={}\n", ""),
            root.display()
        ),
    )
    .unwrap();
    let server = Mash {
        runtime: None,
        paths: Arc::new(Paths {
            config: Some(config),
            models_dir: Some(models),
        }),
        gate: Arc::new(tokio::sync::Mutex::new(())),
        model_work: Arc::new(tokio::sync::Semaphore::new(1)),
    };
    let (server_io, client_io) = tokio::io::duplex(64 * 1024);
    let serving = tokio::spawn(async move { server.serve(server_io).await.unwrap() });
    let client = ().serve(client_io).await.unwrap();
    let server = serving.await.unwrap();
    let indexed = client
        .call_tool(CallToolRequestParams::new("index"))
        .await
        .unwrap();
    assert_ne!(indexed.is_error, Some(true), "{indexed:?}");
    let listed = client
        .call_tool(
            CallToolRequestParams::new("list_chats").with_arguments(
                json!({"provider":["claude-code"],"sort":"title"})
                    .as_object()
                    .unwrap()
                    .clone(),
            ),
        )
        .await
        .unwrap();
    assert_ne!(listed.is_error, Some(true), "{listed:?}");
    let listed = listed.structured_content.unwrap();
    let threads = listed["chats"].as_array().unwrap();
    assert_eq!(threads.len(), 2);
    let selected = threads
        .iter()
        .find(|thread| thread["chat_id"] == "selected")
        .unwrap();
    let before = backend
        .store
        .head_revision(&backend.identity)
        .await
        .unwrap();
    // Search must use existing views even when bronze no longer exists.
    std::fs::remove_dir_all(&root).unwrap();
    let defaults = client
        .call_tool(
            CallToolRequestParams::new("search").with_arguments(
                json!({"query":"authentication"})
                    .as_object()
                    .unwrap()
                    .clone(),
            ),
        )
        .await
        .unwrap();
    assert_ne!(defaults.is_error, Some(true), "{defaults:?}");
    let defaults = defaults.structured_content.unwrap();
    assert_eq!(defaults["unit"], "messages");
    assert_eq!(defaults["results"].as_array().unwrap().len(), 1);
    let overridden = client
        .call_tool(
            CallToolRequestParams::new("search").with_arguments(
                json!({"query":"authentication","unit":"chats", "limit":2})
                    .as_object()
                    .unwrap()
                    .clone(),
            ),
        )
        .await
        .unwrap();
    assert_ne!(overridden.is_error, Some(true), "{overridden:?}");
    assert_eq!(overridden.structured_content.unwrap()["unit"], "chats");
    let found = client.call_tool(CallToolRequestParams::new("search").with_arguments(json!({"query":"authentication","unit":"messages","provider":[selected["provider"]],"chat":[selected["chat_id"]]}).as_object().unwrap().clone())).await.unwrap();
    assert_ne!(found.is_error, Some(true), "{found:?}");
    let found = found.structured_content.unwrap();
    let results = found["results"].as_array().unwrap();
    assert_ne!(results.as_slice(), &[] as &[serde_json::Value]);
    assert!(
        results
            .iter()
            .all(|message| message["chat_id"] == "selected")
    );
    assert_eq!(
        backend
            .store
            .head_revision(&backend.identity)
            .await
            .unwrap(),
        before
    );
    client.cancel().await.unwrap();
    server.cancel().await.unwrap();
    backend.cleanup().await;
}

#[tokio::test]
async fn sdk_lists_metadata_without_model_or_mutation_permits() {
    let directory = tempfile::tempdir().unwrap();
    let queries = Arc::new(std::sync::Mutex::new(Vec::new()));
    let captured = queries.clone();
    let router = axum::Router::new().route(
        "/v1/chats",
        axum::routing::post(
            move |axum::Json(request): axum::Json<crate::chat_catalog::Request>| {
                captured.lock().unwrap().push(request);
                async { axum::Json(catalog_page()) }
            },
        ),
    );
    let fixture = service::Fixture::start(directory.path(), router, "").await;
    let mutation = fixture.mash.gate.lock().await;
    let client = fixture.client().await;
    let result = tokio::time::timeout(
        crate::test_support::HANG_GUARD,
        client.call_tool(
            CallToolRequestParams::new("list_chats").with_arguments(
                json!({
                    "provider":["codex"], "title_contains":"CBIOportal", "after":2,
                    "sort":"title", "direction":"asc", "limit":1, "diagnostics":true,
                    "reference_kind":"commit", "reference_key":"abc1234"
                })
                .as_object()
                .unwrap()
                .clone(),
            ),
        ),
    )
    .await
    .unwrap()
    .unwrap();
    assert_ne!(result.is_error, Some(true), "{result:?}");
    let body = result.structured_content.unwrap();
    assert_eq!(body["chats"][0]["chat_id"], "orientation");
    assert_eq!(body["chats"][0]["provider"], "codex");
    assert_eq!(body["chats"][0]["updated_at"], 3000);
    assert_eq!(body["chats"][0]["node_id"], "machine");
    assert_eq!(body["chats"][0]["references"][0]["relation"], "made");
    assert_eq!(
        body["chats"][0]["references"][0]["message_id"],
        "commit-message"
    );
    assert_eq!(body["next_offset"], json!(null));
    assert_eq!(body["diagnostics"]["returned_results"], 1);
    {
        let queries = queries.lock().unwrap();
        assert_eq!(queries.len(), 1);
        assert_eq!(queries[0].provider, [Provider::Codex]);
        assert_eq!(queries[0].title_contains.as_deref(), Some("CBIOportal"));
        assert_eq!(queries[0].after, Some(2));
        assert_eq!(queries[0].limit, 1);
        assert_eq!(queries[0].reference_key.as_deref(), Some("abc1234"));
        assert_eq!(
            queries[0].reference_kind,
            Some(mash_model::references::Kind::Commit)
        );
        assert_eq!(serde_json::to_value(queries[0].sort).unwrap(), "title");
        assert_eq!(serde_json::to_value(queries[0].direction).unwrap(), "asc");
    }
    assert!(!directory.path().join("missing-models").exists());
    assert!(!directory.path().join("index.sqlite3").exists());
    drop(mutation);
    for arguments in [
        json!({"limit":0}),
        json!({"sort":"unknown"}),
        json!({"extra":true}),
    ] {
        let response = client
            .call_tool(
                CallToolRequestParams::new("list_chats")
                    .with_arguments(arguments.as_object().unwrap().clone()),
            )
            .await
            .unwrap();
        assert_eq!(response.is_error, Some(true));
    }
    assert_eq!(queries.lock().unwrap().len(), 1);
    client.cancel().await.unwrap();
}

fn catalog_page() -> crate::chat_catalog::Page {
    crate::chat_catalog::Page {
        chats: vec![crate::chat_catalog::Chat {
            chat_id: "orientation".into(),
            provider: Provider::Codex,
            node_id: "machine".into(),
            metadata: crate::search_results::ChatMetadata {
                title: Some("cBioPortal migration".into()),
                project: Some("/work/cbioportal".into()),
                created_at: Some(1000),
                updated_at: Some(3000),
                ..Default::default()
            },
            first_message_id: None,
            subagents: 0,
            references: vec![mash_model::references::Reference {
                message_id: "commit-message".into(),
                kind: mash_model::references::Kind::Commit,
                repository: "github.com/example/atlas".into(),
                key: "abc1234".into(),
                relation: mash_model::references::Relation::Made,
            }],
        }],
        next_offset: None,
    }
}
