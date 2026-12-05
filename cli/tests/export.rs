use super::*;

fn archive_arguments(directory: &Path) -> Vec<String> {
    vec![
        "--config".into(),
        directory.join("node.toml").to_str().unwrap().into(),
        "--db".into(),
        directory.join("unused.sqlite3").to_str().unwrap().into(),
        "--models-dir".into(),
        directory.join("no-models").to_str().unwrap().into(),
    ]
}

fn archive_command(directory: &Path, arguments: &[&str]) -> std::process::Output {
    Command::cargo_bin("mash")
        .unwrap()
        .args(archive_arguments(directory))
        .args(arguments)
        .output()
        .unwrap()
}

fn archive_json(directory: &Path, arguments: &[&str]) -> Value {
    let output = archive_command(directory, arguments);
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    serde_json::from_slice(&output.stdout).unwrap()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn cli_archive_roundtrip_preserves_history_and_replays_import_receipt() {
    let source = tempfile::tempdir().unwrap();
    let target = tempfile::tempdir().unwrap();
    let first = mash_server::test_support::Service::start(source.path()).await;
    let second = mash_server::test_support::Service::start(target.path()).await;
    let history = source.path().join("session.jsonl");
    std::fs::write(&history, r#"{"type":"user","sessionId":"thread","uuid":"message","message":{"role":"user","content":"needle canonical evidence"}}"#).unwrap();
    let mut configuration: toml::Value = toml::from_str(&first.configuration()).unwrap();
    configuration["providers"] = toml::toml! {
        claude-code = { roots = [(history.to_str().unwrap())] }
    }
    .into();
    std::fs::write(
        source.path().join("node.toml"),
        toml::to_string(&configuration).unwrap(),
    )
    .unwrap();
    std::fs::write(target.path().join("node.toml"), second.configuration()).unwrap();
    archive_json(source.path(), &["index", "--all-history"]);
    let directory = source.path().join("archive");
    let archive_path = directory.to_str().unwrap();
    let exported = archive_json(source.path(), &["export", archive_path]);
    assert_eq!(exported["manifest"]["chats"], 1);
    assert_eq!(exported["manifest"]["messages"], 1);
    let files: std::collections::BTreeSet<_> = std::fs::read_dir(&directory)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().to_str().unwrap().to_owned())
        .collect();
    assert_eq!(
        files,
        ["history.jsonl".into(), "manifest.json".into()].into()
    );
    assert!(
        !archive_command(source.path(), &["export", archive_path])
            .status
            .success()
    );
    assert!(
        !archive_command(source.path(), &["import", archive_path])
            .status
            .success()
    );
    let bytes = std::fs::read(directory.join("history.jsonl")).unwrap();
    let mut corrupted = bytes.clone();
    corrupted[0] = b'!';
    std::fs::write(directory.join("history.jsonl"), corrupted).unwrap();
    assert!(
        !archive_command(target.path(), &["import", archive_path])
            .status
            .success()
    );
    std::fs::write(directory.join("history.jsonl"), &bytes).unwrap();
    let imported = archive_json(target.path(), &["import", archive_path]);
    assert_eq!(imported["search_ready"], true);
    assert_eq!(imported["receipt"]["messages"], 1);
    let replayed = archive_json(target.path(), &["import", archive_path]);
    assert_eq!(imported["receipt"], replayed["receipt"]);
    let results = archive_json(
        target.path(),
        &["search", "needle", "--intent", "exact-mention"],
    );
    assert_eq!(results["results"].as_array().unwrap().len(), 1);
    let listing = archive_json(target.path(), &["list-chats"]);
    let message = listing["chats"][0]["lookup"]["view"]["id"]
        .as_str()
        .unwrap();
    let view = archive_json(target.path(), &["view", message]);
    assert_eq!(view["messages"][0]["content"], "needle canonical evidence");
    for path in [source.path(), target.path()] {
        assert!(!path.join("unused.sqlite3").exists());
        assert!(!path.join("no-models").exists());
    }
    first.cleanup().await;
    second.cleanup().await;
}
