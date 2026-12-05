use super::*;

fn write_chat(root: &Path, id: &str, content: &str) {
    std::fs::write(
        root.join(format!("{id}.jsonl")),
        serde_json::to_vec(&serde_json::json!({
            "type":"user", "sessionId":id, "uuid":format!("{id}-message"),
            "message":{"role":"user","content":content}
        }))
        .unwrap(),
    )
    .unwrap();
}

fn scores(fixture: &Fixture, models: &Path) -> Value {
    let output = Command::cargo_bin("mash")
        .unwrap()
        .env("HOME", fixture.path())
        .args([
            "--config",
            fixture.path().join("node.toml").to_str().unwrap(),
            "--models-dir",
            models.to_str().unwrap(),
            "search",
            "canonical",
            "--intent",
            "related-discussion",
            "--ranking",
            "fusion",
            "--unit",
            "messages",
        ])
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    serde_json::from_slice::<Value>(&output.stdout).unwrap()["results"].clone()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "requires explicitly installed MASH_TEST_MODELS_DIR"]
async fn cli_noop_preserves_semantic_scores_and_forget_works_without_provider_files() {
    let models = std::path::PathBuf::from(std::env::var_os("MASH_TEST_MODELS_DIR").unwrap());
    let fixture = Fixture::with_models(&models).await;
    let root = fixture.path().join("claude");
    std::fs::create_dir(&root).unwrap();
    fixture.provider(Provider::ClaudeCode, &root);
    write_chat(
        &root,
        "compilation",
        "canonical compilation and build errors",
    );
    write_chat(&root, "retrieval", "canonical retrieval and search ranking");
    fixture.json(&["index", "--all-history"]);
    let before = fixture
        .service
        .store
        .history()
        .head(&fixture.service.identity)
        .await
        .unwrap()
        .unwrap();
    let original = scores(&fixture, &models);
    assert_eq!(original.as_array().unwrap().len(), 2);
    fixture.json(&["index", "--all-history"]);
    let after = fixture
        .service
        .store
        .history()
        .head(&fixture.service.identity)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(after.revision, before.revision);
    let semantic = |rows: &Value| {
        rows.as_array()
            .unwrap()
            .iter()
            .map(|row| {
                (
                    row["id"].as_str().unwrap().to_owned(),
                    row["semantic_score"].as_f64().unwrap(),
                )
            })
            .collect::<std::collections::BTreeMap<_, _>>()
    };
    assert_eq!(semantic(&scores(&fixture, &models)), semantic(&original));

    write_chat(
        &root,
        "compilation",
        "canonical updated compiler caching topic",
    );
    fixture.json(&["index", "--all-history"]);
    assert_ne!(scores(&fixture, &models), original);
    std::fs::remove_dir_all(&root).unwrap();
    assert_eq!(fixture.json(&["forget", "compilation"])["forgotten"], true);
    let remaining = scores(&fixture, &models);
    assert_eq!(remaining.as_array().unwrap().len(), 1);
    assert_eq!(remaining[0]["chat_id"], "retrieval");
    assert_eq!(fixture.json(&["status"])["ready"], true);
    assert!(!fixture.path().join("absent-models").exists());
    fixture.cleanup().await;
}
