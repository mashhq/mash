use super::*;

#[tokio::test]
async fn invalid_vector_overrides_bypass_models_and_service_requests() {
    let root = tempfile::tempdir().unwrap();
    let config = root.path().join("node.toml");
    std::fs::write(&config, "version=1\nproviders={}\n[server]\napi_url='http://127.0.0.1:9'\ngroup_id='group'\nnode_id='machine'\ntoken_env='PATH'\n").unwrap();
    let models = root.path().join("absent-models");
    let server = Mash {
        runtime: None,
        paths: Arc::new(Paths {
            config: Some(config),
            db: None,
            models_dir: Some(models.clone()),
        }),
        gate: Arc::new(tokio::sync::Mutex::new(())),
        model_work: Arc::new(tokio::sync::Semaphore::new(0)),
    };
    for (intent, policy) in [
        (
            "related-discussion",
            json!({"algorithm":"hnsw","ef_runtime":0}),
        ),
        (
            "related-discussion",
            json!({"algorithm":"hnsw","ef_runtime":4097}),
        ),
        ("exact-mention", json!({"algorithm":"exact"})),
        ("exact-mention", json!({"algorithm":"hnsw"})),
    ] {
        let request = serde_json::from_value(
            json!({"query":"cache", "intent":intent, "vector_search":policy}),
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
    for policy in [
        json!({"algorithm":"unknown"}),
        json!({"algorithm":"exact","ef_runtime":80}),
    ] {
        assert!(
            serde_json::from_value::<Search>(json!({"query":"cache", "vector_search":policy}))
                .is_err()
        );
    }
    assert!(!models.exists());
}

#[tokio::test]
#[ignore = "requires installed models and disposable PostgreSQL/Qdrant"]
async fn real_models_mcp_vector_overrides_preserve_service_defaults_and_history() {
    let (server, root, backend) = super::fusion::indexed_fixture().await;
    let config_path = root.path().join("node.toml");
    let config = std::fs::read_to_string(&config_path).unwrap();
    let revision = backend
        .store
        .head_revision(&backend.identity)
        .await
        .unwrap();
    for policy in [
        None,
        Some(json!({"algorithm":"hnsw","ef_runtime":80})),
        None,
        Some(json!({"algorithm":"exact"})),
        None,
    ] {
        let mut args = json!({"query":"cache model", "intent":"related-discussion", "ranking":"fusion", "diagnostics":true, "detail":"extended"});
        if let Some(policy) = &policy {
            args["vector_search"] = policy.clone();
        }
        let response = server
            .search(Parameters(serde_json::from_value(args).unwrap()))
            .await;
        assert_ne!(response.is_error, Some(true), "{response:?}");
        let data = response.structured_content.unwrap();
        assert_eq!(data["results"].as_array().unwrap().len(), 1, "{data}");
        assert_eq!(data["diagnostics"].get("vector_override"), policy.as_ref());
        assert_eq!(std::fs::read_to_string(&config_path).unwrap(), config);
        assert_eq!(
            backend
                .store
                .head_revision(&backend.identity)
                .await
                .unwrap(),
            revision
        );
    }
    backend.cleanup().await;
}
