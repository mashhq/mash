use super::*;

#[tokio::test]
async fn invalid_fusion_overrides_bypass_busy_model_work_and_leave_paths_untouched() {
    let root = tempfile::tempdir().unwrap();
    let config = root.path().join("node.toml");
    std::fs::write(&config, "version=1\nproviders={}\n[server]\napi_url='http://127.0.0.1:9'\ngroup_id='group'\nnode_id='machine'\ntoken_env='PATH'\n").unwrap();
    let database = root.path().join("missing.sqlite3");
    let models = root.path().join("missing-models");
    let server = Mash {
        runtime: None,
        paths: Arc::new(Paths {
            config: Some(config),
            db: Some(database.clone()),
            models_dir: Some(models.clone()),
        }),
        gate: Arc::new(tokio::sync::Mutex::new(())),
        model_work: Arc::new(tokio::sync::Semaphore::new(0)),
    };
    for (intent, fusion) in [
        ("related-discussion", json!({"lexical_weight":0})),
        ("related-discussion", json!({"rank_constant":1001})),
        ("related-discussion", json!({"semantic_weight":101})),
        ("exact-mention", json!({"semantic_weight":4})),
    ] {
        let request: Search =
            serde_json::from_value(json!({"query":"database", "intent":intent, "fusion":fusion}))
                .unwrap();
        let result = tokio::time::timeout(
            crate::test_support::HANG_GUARD,
            server.search(Parameters(request)),
        )
        .await
        .unwrap();
        assert_eq!(result.is_error, Some(true));
        assert_eq!(result.structured_content.unwrap()["error"]["kind"], "usage");
    }
    for ranking in ["fusion", "contextual-rerank"] {
        let request: Search = serde_json::from_value(
            json!({"query":"database", "intent":"exact-mention", "ranking":ranking}),
        )
        .unwrap();
        let result = tokio::time::timeout(
            crate::test_support::HANG_GUARD,
            server.search(Parameters(request)),
        )
        .await
        .unwrap();
        assert_eq!(result.is_error, Some(true));
        assert_eq!(result.structured_content.unwrap()["error"]["kind"], "usage");
    }
    assert!(
        serde_json::from_value::<Search>(json!({"query":"database", "ranking":"unknown"})).is_err()
    );
    std::fs::write(
        root.path().join("node.toml"),
        "version=1\nproviders={}\n[views.query]\nintent='exact-mention'\n[server]\napi_url='http://127.0.0.1:9'\ngroup_id='group'\nnode_id='machine'\ntoken_env='PATH'\n",
    )
    .unwrap();
    let request: Search =
        serde_json::from_value(json!({"query":"database", "ranking":"fusion"})).unwrap();
    let result = tokio::time::timeout(
        crate::test_support::HANG_GUARD,
        server.search(Parameters(request)),
    )
    .await
    .unwrap();
    assert_eq!(result.is_error, Some(true));
    assert_eq!(result.structured_content.unwrap()["error"]["kind"], "usage");
    assert!(!database.exists());
    assert!(!models.exists());
}

#[test]
fn removed_vector_routing_options_are_rejected_by_the_mcp_schema() {
    for argument in [
        json!({"local":true}),
        json!({"shared":true}),
        json!({"shared_vector_search":{"algorithm":"exact"}}),
        json!({"shared_vector_search":{"algorithm":"hnsw","ef_runtime":80}}),
    ] {
        let mut request = json!({"query":"database","intent":"related-discussion"});
        request
            .as_object_mut()
            .unwrap()
            .extend(argument.as_object().unwrap().clone());
        assert!(serde_json::from_value::<Search>(request).is_err());
    }
}

#[tokio::test]
async fn semantic_search_checks_service_capabilities_before_busy_model_admission() {
    let root = tempfile::tempdir().unwrap();
    let transport = crate::test_support::vector::Service::with_dense(false).await;
    let config = root.path().join("node.toml");
    std::fs::write(
        &config,
        transport.configuration().replace("[shared]", "[server]"),
    )
    .unwrap();
    let server = Mash {
        runtime: None,
        paths: Arc::new(Paths {
            config: Some(config),
            db: Some(root.path().join("absent.sqlite3")),
            models_dir: Some(root.path().join("absent-models")),
        }),
        gate: Arc::new(tokio::sync::Mutex::new(())),
        model_work: Arc::new(tokio::sync::Semaphore::new(0)),
    };
    let request =
        serde_json::from_value(json!({"query":"database","intent":"related-discussion"})).unwrap();
    let result = tokio::time::timeout(
        crate::test_support::HANG_GUARD,
        server.search(Parameters(request)),
    )
    .await
    .unwrap();
    assert_eq!(result.structured_content.unwrap()["error"]["kind"], "usage");
    assert!(!root.path().join("absent.sqlite3").exists());
    assert!(!root.path().join("absent-models").exists());
}

fn configuration(
    root: &std::path::Path,
    backend: &mash_server::test_support::Service,
    constant: u16,
    lexical: u16,
) -> String {
    format!(
        "{}\n[providers.codex]\nroots=[{:?}]\n[views.query]\nintent='related-discussion'\nunit='messages'\n[views.query.fusion]\nrank_constant={constant}\nlexical_weight={lexical}\nsemantic_weight=2\n",
        backend.configuration().replace("providers={}\n", ""),
        root.join("codex").to_str().unwrap(),
    )
}

pub(super) async fn indexed_fixture()
-> (Mash, tempfile::TempDir, mash_server::test_support::Service) {
    let root = tempfile::tempdir().unwrap();
    let models = std::path::PathBuf::from(
        std::env::var_os("MASH_TEST_MODELS_DIR").expect("explicit installed models"),
    );
    let backend = mash_server::test_support::Service::start_with_models(root.path(), &models).await;
    let source = root.path().join("codex");
    std::fs::create_dir(&source).unwrap();
    std::fs::write(source.join("session.jsonl"), concat!(
        "{\"type\":\"session_meta\",\"payload\":{\"id\":\"thread\"}}\n",
        "{\"type\":\"response_item\",\"payload\":{\"type\":\"message\",\"role\":\"user\",\"content\":[{\"type\":\"input_text\",\"text\":\"cache model\"}]}}\n"
    )).unwrap();
    let config = root.path().join("node.toml");
    std::fs::write(&config, configuration(root.path(), &backend, 10, 4)).unwrap();
    let server = Mash {
        runtime: None,
        paths: Arc::new(Paths {
            config: Some(config),
            db: None,
            models_dir: Some(models),
        }),
        gate: Arc::new(tokio::sync::Mutex::new(())),
        model_work: Arc::new(tokio::sync::Semaphore::new(1)),
    };
    core::execute(Request {
        paths: server.paths.as_ref().clone(),
        operation: Operation::Index(IndexRequest {
            all_history: true,
            ..Default::default()
        }),
    })
    .await
    .unwrap();
    std::fs::remove_dir_all(source).unwrap();
    (server, root, backend)
}

#[tokio::test]
#[ignore = "requires installed MASH_TEST_MODELS_DIR and disposable Qdrant REST/gRPC endpoints"]
async fn real_models_mcp_thread_excerpts_preserve_projection_locations() {
    let (server, _root, backend) = indexed_fixture().await;
    let before = backend
        .store
        .head_revision(&backend.identity)
        .await
        .unwrap();
    let (server_io, client_io) = tokio::io::duplex(64 * 1024);
    let task = tokio::spawn(async move { server.serve(server_io).await.unwrap() });
    let client = ().serve(client_io).await.unwrap();
    let service = task.await.unwrap();
    let args = json!({"query":"cache model", "intent":"exact-mention", "unit":"chats","detail":"extended"});
    let result = client
        .call_tool(
            CallToolRequestParams::new("search").with_arguments(args.as_object().unwrap().clone()),
        )
        .await
        .unwrap();
    assert_ne!(result.is_error, Some(true), "{result:?}");
    let data = result.structured_content.unwrap();
    let crate::search_results::Results::Chats(threads) =
        serde_json::from_value(data["results"].clone()).unwrap()
    else {
        panic!("chats")
    };
    assert_eq!(threads.len(), 1);
    let anchor = &threads[0].matches[0];
    assert_eq!(anchor.snippet, "cache model");
    assert_eq!(
        anchor.projection_span,
        crate::search_results::ProjectionSpan {
            start_char: 0,
            end_char: 11
        }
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
    service.cancel().await.unwrap();
    backend.cleanup().await;
}

#[tokio::test]
#[ignore = "requires installed MASH_TEST_MODELS_DIR and disposable Qdrant REST/gRPC endpoints"]
async fn real_models_mcp_ranking_defaults_reload_without_indexing() {
    let (server, root, backend) = indexed_fixture().await;
    let before = backend
        .store
        .head_revision(&backend.identity)
        .await
        .unwrap();
    let (server_io, client_io) = tokio::io::duplex(64 * 1024);
    let task = tokio::spawn(async move { server.serve(server_io).await.unwrap() });
    let client = ().serve(client_io).await.unwrap();
    let service = task.await.unwrap();
    for (ranking, override_ranking, expected) in [
        ("contextual-rerank", None, "contextual-rerank"),
        ("contextual-rerank", Some("fusion"), "fusion"),
        ("contextual-rerank", None, "contextual-rerank"),
        ("fusion", Some("contextual-rerank"), "contextual-rerank"),
        ("fusion", None, "fusion"),
    ] {
        let config = configuration(root.path(), &backend, 10, 4).replace(
            "unit='messages'",
            &format!("unit='messages'\nranking='{ranking}'"),
        );
        std::fs::write(root.path().join("node.toml"), config).unwrap();
        let mut args = json!({"query":"cache model", "diagnostics":true});
        if let Some(override_ranking) = override_ranking {
            args["ranking"] = json!(override_ranking);
        }
        let response = client
            .call_tool(
                CallToolRequestParams::new("search")
                    .with_arguments(args.as_object().unwrap().clone()),
            )
            .await
            .unwrap();
        assert_ne!(response.is_error, Some(true), "{response:?}");
        let result = response.structured_content.unwrap();
        assert_eq!(result["results"].as_array().unwrap().len(), 1);
        assert_eq!(result["diagnostics"]["ranking"], expected);
        let stages = result["diagnostics"]["stages"].as_array().unwrap();
        assert_eq!(
            stages.iter().any(|s| s["stage"] == "rerank"),
            expected == "contextual-rerank"
        );
        assert_eq!(
            backend
                .store
                .head_revision(&backend.identity)
                .await
                .unwrap(),
            before
        );
    }
    client.cancel().await.unwrap();
    service.cancel().await.unwrap();
    backend.cleanup().await;
}

#[tokio::test]
#[ignore = "requires installed MASH_TEST_MODELS_DIR and disposable Qdrant REST/gRPC endpoints"]
async fn real_models_mcp_fusion_overrides_inherit_reloaded_defaults_without_indexing() {
    let (server, root, backend) = indexed_fixture().await;
    let before = backend
        .store
        .head_revision(&backend.identity)
        .await
        .unwrap();
    let (server_io, client_io) = tokio::io::duplex(64 * 1024);
    let task = tokio::spawn(async move { server.serve(server_io).await.unwrap() });
    let client = ().serve(client_io).await.unwrap();
    let service = task.await.unwrap();
    for (constant, lexical, override_weight, expected) in [
        (10, 4, None, 6.0 / 11.0),
        (10, 4, Some(5), 9.0 / 11.0),
        (20, 7, Some(5), 12.0 / 21.0),
        (20, 7, None, 9.0 / 21.0),
    ] {
        std::fs::write(
            root.path().join("node.toml"),
            configuration(root.path(), &backend, constant, lexical),
        )
        .unwrap();
        let mut args = json!({"query":"cache model","detail":"extended"});
        if let Some(weight) = override_weight {
            args["fusion"] = json!({"semantic_weight":weight});
            args["diagnostics"] = json!(true);
        }
        let response = client
            .call_tool(
                CallToolRequestParams::new("search")
                    .with_arguments(args.as_object().unwrap().clone()),
            )
            .await
            .unwrap();
        assert_ne!(response.is_error, Some(true), "{response:?}");
        let results = response.structured_content.unwrap();
        let hits = results["results"].as_array().unwrap();
        assert_eq!(hits.len(), 1);
        assert!((hits[0]["fusion_score"].as_f64().unwrap() - expected).abs() < 1e-6);
        if let Some(weight) = override_weight {
            let diagnostics = &results["diagnostics"];
            assert_eq!(diagnostics["fusion"]["semantic_weight"], weight);
            assert_eq!(diagnostics["fusion"]["rank_constant"], constant);
            assert_eq!(diagnostics["requested_scope"], "shared");
            assert_eq!(diagnostics["returned_results"], 1);
            assert_eq!(
                diagnostics["selected_artifacts"],
                json!(["metadata", "lexical", "dense"])
            );
            assert!(diagnostics["elapsed_ms"].is_u64());
            let stages = diagnostics["stages"].as_array().unwrap();
            for name in ["shared-candidates", "embed", "rerank", "fusion"] {
                let stage = stages.iter().find(|s| s["stage"] == name).unwrap();
                assert_eq!(stage["calls"], 1);
                assert_eq!(stage["completed_calls"], 1);
                assert_eq!(
                    stage["items_out"],
                    if name == "shared-candidates" { 2 } else { 1 }
                );
                assert!(stage["total_us"].as_u64().unwrap() >= stage["max_us"].as_u64().unwrap());
            }
        } else {
            assert!(results.get("diagnostics").is_none());
        }
        assert_eq!(
            backend
                .store
                .head_revision(&backend.identity)
                .await
                .unwrap(),
            before
        );
    }
    client.cancel().await.unwrap();
    service.cancel().await.unwrap();
    backend.cleanup().await;
}
