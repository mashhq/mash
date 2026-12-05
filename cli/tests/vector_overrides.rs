use super::*;

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "requires explicitly installed MASH_TEST_MODELS_DIR"]
async fn cli_forwards_vector_overrides_without_persisting_them() {
    let root = tempfile::tempdir().unwrap();
    let config = root.path().join("node.toml");
    let database = root.path().join("index.sqlite3");
    let models = std::path::PathBuf::from(std::env::var_os("MASH_TEST_MODELS_DIR").unwrap());
    let base = [
        "--config",
        config.to_str().unwrap(),
        "--models-dir",
        models.to_str().unwrap(),
    ];
    let mut service = test_support::vector::Service::new().await;
    let before = service.configuration();
    std::fs::write(&config, &before).unwrap();
    for (algorithm, expected) in [
        (None, None),
        (
            Some("hnsw"),
            Some(serde_json::json!({"algorithm":"hnsw","ef_runtime":80})),
        ),
        (None, None),
        (
            Some("exact"),
            Some(serde_json::json!({"algorithm":"exact"})),
        ),
        (None, None),
    ] {
        let mut args = [
            base.as_slice(),
            &[
                "search",
                "database",
                "--intent",
                "related-discussion",
                "--ranking",
                "fusion",
                "--diagnostics",
            ],
        ]
        .concat();

        if let Some(algorithm) = algorithm {
            args.extend(["--vector-search", algorithm]);
            if algorithm == "hnsw" {
                args.extend(["--hnsw-ef", "80"]);
            }
        }
        let response = run_json(&args);
        assert_eq!(response["shared"], true);
        assert_eq!(response["results"], serde_json::json!([]));
        assert_eq!(
            service.received().await.get("vector_search"),
            expected.as_ref()
        );
        assert_eq!(
            response["diagnostics"].get("vector_override"),
            expected.as_ref()
        );
        assert_eq!(std::fs::read_to_string(&config).unwrap(), before);
        assert!(!database.exists());
    }
}
