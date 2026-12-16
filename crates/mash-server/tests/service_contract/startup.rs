fn assert_startup_rejected(config: &[u8], tokens: &[(&str, &str)], message: &str) {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("server.toml");
    let bytes = std::str::from_utf8(config).map_or_else(|_| config.to_vec(), |text| format!("database_url_env='MASH_STARTUP_DATABASE'\nanalytics_database_url_env='MASH_STARTUP_READER'\n{text}").into_bytes());
    std::fs::write(&path, bytes).unwrap();
    let mut command = assert_cmd::Command::new(
        std::env::var_os("MASH_TEST_SERVER_BINARY").expect("set MASH_TEST_SERVER_BINARY"),
    );
    command
        .args(["--server-config", path.to_str().unwrap()])
        .env_remove("MASH_STARTUP_TOKEN_A")
        .env_remove("MASH_STARTUP_TOKEN_B")
        .timeout(std::time::Duration::from_secs(10));
    for (name, value) in tokens {
        command.env(name, value);
    }
    let output = command.output().unwrap();
    assert!(!output.status.success(), "server unexpectedly started");
    let error: serde_json::Value = serde_json::from_slice(&output.stderr).unwrap();
    assert_eq!(error["error"]["kind"], "configuration");
    assert_eq!(output.stdout, [] as [u8; 0]);
    let stderr = String::from_utf8(output.stderr).unwrap();
    assert!(stderr.contains(message), "{stderr}");
    for (_, token) in tokens {
        assert!(!stderr.contains(token), "credential leaked in error");
    }
}

const STARTUP_NODE: &str = "\n[[nodes]]\ngroup_id = 'test-group'\nnode_id = 'test-node'\ntoken_env = 'MASH_STARTUP_TOKEN_A'\n";
const STARTUP_TOKEN: &str = "startup-test-credential-with-32-bytes";

#[test]
#[ignore = "requires current server binary"]
fn server_rejects_unknown_views_recipe_and_fields_before_backend_access() {
    for recipe in ["embedding_text='typo'", "unknown=true"] {
        let config = format!("version=1\n{STARTUP_NODE}\n[views.build]\n{recipe}\n");
        assert_startup_rejected(config.as_bytes(), &[], "invalid server configuration");
    }
}

#[test]
#[ignore = "requires current server binary"]
fn server_rejects_relative_state_directory_before_backend_access() {
    let config = format!("version=1\ndata_dir='relative/service'\n{STARTUP_NODE}");
    assert_startup_rejected(
        config.as_bytes(),
        &[("MASH_STARTUP_TOKEN_A", STARTUP_TOKEN)],
        "data_dir must be an absolute path",
    );
}

#[test]
#[ignore = "requires current server binary"]
fn server_rejects_invalid_configuration_before_connecting() {
    assert_startup_rejected(b"\xff", &[], "must be UTF-8 TOML");
    assert_startup_rejected(&vec![b' '; 65_537], &[], "exceeds 65536 bytes");
    for (setting, message) in [
        ("version = 2", "requires version 1"),
        (
            "version = 1\nmax_concurrent_uploads = 0",
            "max_concurrent_uploads",
        ),
        (
            "version = 1\nmax_concurrent_uploads = 17",
            "max_concurrent_uploads",
        ),
        ("version = 1\nmax_upload_mib = 0", "max_upload_mib"),
        ("version = 1\nmax_upload_mib = 4097", "max_upload_mib"),
        (
            "version = 1\n[embeddings]\nmodel = 'test'\ndimensions = 0",
            "invalid server configuration",
        ),
        (
            "version = 1\n[embeddings]\nmodel = 'test'\ndimensions = 2049",
            "invalid server configuration",
        ),
        (
            "version = 1\n[embeddings]\nmodel = ' '\ndimensions = 384",
            "invalid server configuration",
        ),
    ] {
        assert_startup_rejected(format!("{setting}{STARTUP_NODE}").as_bytes(), &[], message);
    }
    assert_startup_rejected(b"version = 1\nnodes = []", &[], "configured nodes");
}

#[test]
#[ignore = "requires current server binary"]
fn server_rejects_missing_invalid_and_duplicate_credentials() {
    let config = format!("version = 1{STARTUP_NODE}");
    assert_startup_rejected(config.as_bytes(), &[], "set MASH_STARTUP_TOKEN_A");
    for token in [
        "short".to_owned(),
        "x".repeat(4097),
        format!("{STARTUP_TOKEN} "),
    ] {
        assert_startup_rejected(
            config.as_bytes(),
            &[("MASH_STARTUP_TOKEN_A", &token)],
            "printable ASCII",
        );
    }
    assert_startup_rejected(
        config
            .replace("MASH_STARTUP_TOKEN_A", "1INVALID")
            .as_bytes(),
        &[],
        "invalid credential environment variable name",
    );
    let duplicate_node = format!(
        "{config}{}",
        STARTUP_NODE.replace("MASH_STARTUP_TOKEN_A", "MASH_STARTUP_TOKEN_B")
    );
    assert_startup_rejected(
        duplicate_node.as_bytes(),
        &[
            ("MASH_STARTUP_TOKEN_A", STARTUP_TOKEN),
            (
                "MASH_STARTUP_TOKEN_B",
                "different-startup-credential-32-bytes",
            ),
        ],
        "must be unique",
    );
    let duplicate_token = duplicate_node.replace(
        "node_id = 'test-node'\ntoken_env = 'MASH_STARTUP_TOKEN_B'",
        "node_id = 'other-node'\ntoken_env = 'MASH_STARTUP_TOKEN_B'",
    );
    assert_startup_rejected(
        duplicate_token.as_bytes(),
        &[
            ("MASH_STARTUP_TOKEN_A", STARTUP_TOKEN),
            ("MASH_STARTUP_TOKEN_B", STARTUP_TOKEN),
        ],
        "must be unique",
    );
}

#[test]
#[ignore = "requires current server binary"]
fn server_rejects_removed_backends_and_settings() {
    for setting in [
        "backend = 'postgres'",
        "backend = 'redis'",
        "backend = 'qdrant'",
        "silver_dir = '/obsolete/history'",
        "redis_url_env = 'MASH_UNUSED'",
        "max_connections = 8",
        "redis_max_node_mib = 64",
        "[redis_vector_index]\nalgorithm = 'hnsw'",
        "[qdrant_vector_index]\nalgorithm = 'exact'",
    ] {
        assert_startup_rejected(
            format!("version=1\n{setting}{STARTUP_NODE}").as_bytes(),
            &[],
            "invalid server configuration",
        );
    }
}
#[test]
#[ignore = "requires current server binary"]
fn qdrant_server_rejects_invalid_settings_before_network_access() {
    for (setting, message) in [
        ("", "Qdrant requires qdrant_url_env"),
        ("qdrant_memory = 'disk'", "invalid server configuration"),
        ("qdrant_url_env = '1INVALID'", "invalid credential"),
        (
            "[views.query.vector_search]\nalgorithm='hnsw'\nef_runtime=0",
            "ef_runtime",
        ),
        (
            "[views.query.vector_search]\nalgorithm='exact'\nef_runtime=20",
            "invalid server configuration",
        ),
    ] {
        assert_startup_rejected(
            format!("version=1\n{setting}{STARTUP_NODE}").as_bytes(),
            &[("MASH_STARTUP_TOKEN_A", STARTUP_TOKEN)],
            message,
        );
    }
}

#[tokio::test]
#[ignore = "requires current server binary and disposable PostgreSQL/Qdrant"]
async fn service_startup_owns_state_creates_collections_and_exposes_one_ingestion_route() {
    use super::{FIRST, OTHER, SECOND, Service};
    let mut service = Service::start();
    let output = assert_cmd::Command::new(std::env::var_os("MASH_TEST_SERVER_BINARY").unwrap())
        .arg("--server-config")
        .arg(service.configuration_path())
        .env("MASH_HTTP_FIRST", FIRST)
        .env("MASH_HTTP_SECOND", SECOND)
        .env("MASH_HTTP_OTHER", OTHER)
        .timeout(std::time::Duration::from_secs(10))
        .output()
        .unwrap();
    assert!(!output.status.success());
    let failure = String::from_utf8(output.stderr).unwrap();
    assert!(
        failure.contains("another Mash server is using this data_dir"),
        "{failure}"
    );
    assert!(!failure.contains(FIRST));

    let origin = std::env::var("MASH_TEST_QDRANT_URL").unwrap();
    let client = reqwest::Client::new();
    for kind in ["state", "messages"] {
        let collection = format!(
            "mash_views_{}_{kind}",
            blake3::hash(service.group().as_bytes()).to_hex()
        );
        let response = client
            .get(format!("{origin}/collections/{collection}"))
            .send()
            .await
            .unwrap();
        assert_eq!(response.status(), reqwest::StatusCode::OK);
    }
    for route in ["index", "attachment-upload", "connector-batches", "sync"] {
        assert_eq!(
            service
                .post(route, FIRST, &serde_json::json!({}))
                .await
                .status(),
            reqwest::StatusCode::NOT_FOUND
        );
    }
    assert_eq!(
        service.get("sync", FIRST).await.status(),
        reqwest::StatusCode::NOT_FOUND
    );
    let before: serde_json::Value = service.get("freshness", FIRST).await.json().await.unwrap();
    service.restart();
    let after: serde_json::Value = service.get("freshness", FIRST).await.json().await.unwrap();
    assert_eq!(after["group_views"], before["group_views"]);
    assert_eq!(after["nodes"], before["nodes"]);
    let accepted = service
        .upload(
            FIRST,
            &super::ingestion::upload(
                1,
                mash_ingest::ingestion::Command::StartScan {
                    scan: "first".into(),
                    provider: mash_model::provider::Provider::Codex,
                    interpretation_version: mash_ingest::certificate::interpretation_version(
                        mash_model::provider::Provider::Codex,
                    ),
                    authoritative: false,
                    cutoff_modified_ns: None,
                    selection: mash_ingest::ingestion::Selection::Everything,
                },
            ),
        )
        .await;
    assert_eq!(accepted.sequence, 1);
    service.cleanup().await;
}
