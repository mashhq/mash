use super::service::Fixture;
use super::*;
use mash_ingest::ingestion::Command as Ingestion;
use mash_model::provider::Provider;

mod fixtures;
mod memory;
mod models;
use fixtures::{chat, seed_canonical, upload};

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn cli_service_authentication_is_independent_of_executable_search_path_length() {
    let fixture = Fixture::new().await;
    fixture.service.seed(&chat(Some(""))).await;
    let repetitions = 8192 / fixture.path().as_os_str().len() + 1;
    let path = std::env::join_paths(std::iter::repeat_n(fixture.path(), repetitions)).unwrap();
    assert!(path.len() > 4096);
    let output = fixture
        .command(&["view", "message"])
        .env("PATH", path)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let response: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(response["messages"][0]["content"], "canonical tool output");
    fixture.cleanup().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn canonical_cli_view_and_catalog_read_history_before_search_certification() {
    let fixture = Fixture::new().await;
    seed_canonical(&fixture, Some("")).await;
    let response = fixture.json(&["view", "message"]);
    assert_eq!(response["messages"][0]["content"], "canonical tool output");
    let response = fixture.json(&["list-chats"]);
    assert_eq!(response["chats"].as_array().unwrap().len(), 1);
    let status = fixture.json(&["status"]);
    assert_eq!(status["ready"], false);
    assert_eq!(status["history"]["nodes"][0]["lexical_current"], false);
    assert!(!fixture.path().join("absent-models").exists());
    fixture.cleanup().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn server_mutation_admission_preserves_cli_reads_and_recovers() {
    let fixture = Fixture::new().await;
    fixture.service.seed(&chat(Some(""))).await;
    let active = fixture.service.mutations.acquire_many(4).await.unwrap();
    let waiters = fixture.service.waiters.acquire_many(32).await.unwrap();
    let output = fixture
        .command(&["forget", "session"])
        .timeout(HANG_GUARD)
        .output()
        .unwrap();
    assert!(!output.status.success());
    let error: Value = serde_json::from_slice(&output.stderr).unwrap();
    assert_eq!(error["error"]["retryable"], true, "{error}");
    assert!(
        error["error"]["message"]
            .as_str()
            .unwrap()
            .contains("mutation capacity is busy")
    );
    assert_eq!(
        fixture.json(&["view", "message"])["messages"]
            .as_array()
            .unwrap()
            .len(),
        1
    );
    assert_eq!(fixture.json(&["status"])["ready"], true);
    drop(waiters);
    drop(active);
    assert_eq!(fixture.json(&["forget", "session"])["forgotten"], true);
    assert_eq!(
        fixture.json(&["list-chats"])["chats"]
            .as_array()
            .unwrap()
            .as_slice(),
        &[] as &[Value]
    );
    fixture.cleanup().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn cli_scoped_coverage_counts_canonical_rows_without_search_readiness() {
    let fixture = Fixture::new().await;
    seed_canonical(&fixture, Some("")).await;
    let body = fixture.json(&["status", "--coverage", "--provider", "codex"]);
    assert_eq!(body["coverage"]["members"][0]["retained"]["messages"], 1);
    assert_eq!(body["coverage"]["absence_proven"], false);
    assert_eq!(body["ready"], false);
    let empty = fixture.json(&[
        "status",
        "--coverage",
        "--provider",
        "codex",
        "--after",
        "1",
        "--before",
        "2",
    ]);
    assert_eq!(empty["coverage"]["members"][0]["retained"]["messages"], 0);
    assert_eq!(empty["coverage"]["absence_proven"], false);
    fixture.cleanup().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn status_reports_resolved_service_configuration_and_provider_roots() {
    let fixture = Fixture::new().await;
    let claude = fixture.path().join("remote-claude");
    let codex = fixture.path().join("remote-codex");
    fixture.provider(Provider::ClaudeCode, &claude);
    fixture.provider(Provider::Codex, &codex);
    fixture.configure(|configuration| {
        configuration.insert(
            "index".into(),
            toml::Value::try_from(toml::toml! {since_days=30}).unwrap(),
        );
    });
    let body = fixture.json(&["status"]);
    let configuration = &body["configuration"];
    assert_eq!(
        configuration["path"],
        fixture
            .path()
            .join("node.toml")
            .canonicalize()
            .unwrap()
            .to_str()
            .unwrap()
    );
    assert_eq!(configuration["loaded"], true);
    assert_eq!(
        configuration["providers"],
        serde_json::json!({
            "claude-code": {"roots": [claude]}, "codex": {"roots": [codex]}
        })
    );
    assert_eq!(configuration["index"], serde_json::json!({"since_days":30}));
    assert_eq!(configuration["server"]["api_url"], fixture.service.url);
    assert_eq!(
        configuration["server"]["group_id"],
        fixture.service.identity.group_id
    );
    assert_eq!(
        configuration["server"]["node_id"],
        fixture.service.identity.node_id
    );
    assert_eq!(configuration["server"]["token_env"], "MASH_TEST_API_TOKEN");
    assert!(
        !serde_json::to_string(configuration)
            .unwrap()
            .contains(&std::env::var("MASH_TEST_API_TOKEN").unwrap())
    );
    fixture.cleanup().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn status_before_first_index_is_not_ready_and_completed_empty_index_is_ready() {
    let fixture = Fixture::new().await;
    let absent = fixture.json(&["status"]);
    assert_eq!(absent["ready"], false);
    assert_eq!(
        absent["history"]["nodes"].as_array().unwrap().as_slice(),
        &[] as &[Value]
    );
    let root = fixture.path().join("codex");
    std::fs::create_dir(&root).unwrap();
    fixture.provider(Provider::Codex, &root);
    let indexed = fixture.json(&["index"]);
    assert_eq!(indexed["uploaded_sources"], 0);
    assert_eq!(indexed["rejected_sources"], 0);
    let status = fixture.json(&["status"]);
    assert_eq!(status["ready"], true, "{status}");
    assert_eq!(status["history"]["nodes"][0]["messages"], 0);
    assert_eq!(
        status["history"]["nodes"][0]["source_coverage"]["completeness"],
        "complete"
    );
    assert!(!fixture.path().join("absent-models").exists());
    fixture.cleanup().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn lexical_readiness_uses_certification_and_pending_source_coverage() {
    let fixture = Fixture::new().await;
    let last = seed_canonical(&fixture, None).await;
    assert_eq!(fixture.json(&["status"])["ready"], false);
    fixture
        .service
        .store
        .ingest(&fixture.service.identity, &last)
        .await
        .unwrap();
    let complete = fixture.json(&["status"]);
    assert_eq!(complete["ready"], true);
    assert_eq!(
        complete["history"]["nodes"][0]["artifacts"],
        serde_json::json!({
            "metadata":"ready", "lexical":"ready", "dense":"disabled"
        })
    );
    let pending = upload(
        6,
        Ingestion::StartScan {
            scan: "next".into(),
            provider: Provider::Codex,
            interpretation_version: mash_ingest::certificate::interpretation_version(
                Provider::Codex,
            ),
            authoritative: false,
            cutoff_modified_ns: None,
            selection: mash_ingest::ingestion::Selection::Everything,
        },
    );
    fixture
        .service
        .store
        .history()
        .ingest(&fixture.service.identity, &pending)
        .await
        .unwrap();
    let status = fixture.json(&["status"]);
    assert_eq!(status["ready"], false, "{status}");
    assert_eq!(status["history"]["nodes"][0]["lexical_current"], false);
    let finished = upload(
        7,
        Ingestion::FinishScan {
            scan: "next".into(),
            complete: true,
        },
    );
    fixture
        .service
        .store
        .ingest(&fixture.service.identity, &finished)
        .await
        .unwrap();
    assert_eq!(fixture.json(&["status"])["ready"], true);
    assert!(!fixture.path().join("absent-models").exists());
    fixture.cleanup().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn status_with_completed_context_only_history_needs_no_embeddings() {
    let fixture = Fixture::new().await;
    fixture.service.seed(&chat(Some(""))).await;
    let status = fixture.json(&["status"]);
    assert_eq!(status["ready"], true);
    let node = &status["history"]["nodes"][0];
    assert_eq!(node["messages"], 1);
    let counts = fixture
        .service
        .store
        .history()
        .counts(&fixture.service.identity)
        .await
        .unwrap();
    assert_eq!(counts.searchable_messages, 0);
    assert_eq!(counts.embeddings, 0);
    assert!(!fixture.path().join("absent-models").exists());
    fixture.cleanup().await;
}
