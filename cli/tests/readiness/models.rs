use super::super::*;
use super::{Fixture, chat};

#[test]
fn concurrent_models_install_returns_a_retryable_error_before_changing_assets() {
    let directory = tempfile::tempdir().unwrap();
    let config = directory.path().join("config.toml");
    std::fs::write(&config, "version=1\nproviders={}\n").unwrap();
    let models = directory.path().join("models");
    create_valid_model_marker(&models);
    let marker = std::fs::read(models.join("installed.json")).unwrap();
    let lock = std::fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .read(true)
        .write(true)
        .open(models.join(".mash-install.lock"))
        .unwrap();
    lock.try_lock().unwrap();
    let output = Command::cargo_bin("mash")
        .unwrap()
        .env("HOME", directory.path())
        .env("USERPROFILE", directory.path())
        .env("XDG_CONFIG_HOME", directory.path().join("config"))
        .args([
            "--config",
            config.to_str().unwrap(),
            "--models-dir",
            models.to_str().unwrap(),
            "models",
            "install",
        ])
        .timeout(HANG_GUARD)
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(6));
    assert_eq!(output.stdout, [] as [u8; 0]);
    let error: Value = serde_json::from_slice(&output.stderr).unwrap();
    assert_eq!(error["error"]["kind"], "model-busy");
    assert_eq!(error["error"]["retryable"], true);
    assert_eq!(error["error"]["recommended_action"], "models install");
    assert_eq!(
        std::fs::read(models.join("installed.json")).unwrap(),
        marker
    );
    assert_eq!(std::fs::read_dir(&models).unwrap().count(), 3);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn oversized_model_metadata_fails_semantic_search_without_changing_assets() {
    let server_models = tempfile::tempdir().unwrap();
    let fixture = Fixture::with_models(server_models.path()).await;
    fixture.service.seed(&chat(Some(""))).await;
    let models = fixture.path().join("absent-models");
    create_valid_model_marker(&models);
    let marker = std::fs::File::create(models.join("installed.json")).unwrap();
    marker.set_len(1024 * 1024 + 1).unwrap();
    let before = fixture.json(&["status"]);
    assert_eq!(before["ready"], true);
    let output = fixture
        .command(&["search", "cbioportal", "--intent", "related-discussion"])
        .timeout(HANG_GUARD)
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(4));
    assert_eq!(output.stdout, [] as [u8; 0]);
    let error: Value = serde_json::from_slice(&output.stderr).unwrap();
    assert_eq!(error["error"]["kind"], "model");
    assert_eq!(error["error"]["recommended_action"], "models install");
    assert_eq!(std::fs::read_dir(&models).unwrap().count(), 2);
    assert_eq!(marker.metadata().unwrap().len(), 1024 * 1024 + 1);
    let after = fixture.json(&["status"]);
    assert_eq!(before["history"], after["history"]);
    fixture.cleanup().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "requires installed MASH_TEST_MODELS_DIR and disposable PostgreSQL/Qdrant"]
async fn certified_dense_history_stays_ready_without_client_query_model_assets() {
    let models = std::path::PathBuf::from(std::env::var_os("MASH_TEST_MODELS_DIR").unwrap());
    let fixture = Fixture::with_models(&models).await;
    fixture.service.seed(&chat(None)).await;
    let status = fixture.json(&["status"]);
    assert_eq!(status["ready"], true);
    let node = &status["history"]["nodes"][0];
    assert_eq!(node["views_current"], true);
    assert_eq!(
        node["artifacts"],
        serde_json::json!({"metadata":"ready","lexical":"ready","dense":"ready"})
    );
    assert!(!fixture.path().join("absent-models").exists());
    let results = fixture.json(&["search", "canonical", "--intent", "exact-mention"]);
    assert_ne!(
        results["results"].as_array().unwrap().as_slice(),
        &[] as &[Value]
    );
    let error = fixture
        .command(&["search", "canonical", "--intent", "related-discussion"])
        .output()
        .unwrap();
    assert_eq!(error_kind(&error), "model");
    assert_eq!(fixture.json(&["status"])["history"], status["history"]);
    fixture.cleanup().await;
}
