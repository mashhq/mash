use super::*;

#[test]
fn analytics_selected_cli_reads_dialogue_and_preserves_chat_identity() {
    let directory = tempfile::tempdir().unwrap();
    let database = directory.path().join("silver.sqlite3");
    let config = directory.path().join("config.toml");
    std::fs::write(&config, "version=1\nproviders={}\n").unwrap();
    let storage = mash_app::storage::Storage::open(&database).unwrap();
    storage.connection.execute_batch("INSERT INTO chats(id,provider,title) VALUES('chat','codex','Example');
        INSERT INTO messages(id,chat_id,ordinal,role,content_packed) VALUES
        ('user-message','chat',0,'user','hello'),('assistant-message','chat',1,'assistant','reply');").unwrap();
    let output = Command::cargo_bin("mash")
        .unwrap()
        .args([
            "--config",
            config.to_str().unwrap(),
            "--db",
            database.to_str().unwrap(),
            "query",
            "--analytics-selection",
        ])
        .write_stdin(r#"{"text":"user"}"#)
        .assert()
        .success()
        .get_output()
        .stdout
        .clone();
    let result: serde_json::Value = serde_json::from_slice(&output).unwrap();
    assert_eq!(result["chats"][0]["id"], "chat");
    assert_eq!(result["messages"].as_array().unwrap().len(), 1);
    assert_eq!(result["messages"][0]["id"], "user-message");
    assert_eq!(
        result["messages"][0]["source_id"],
        result["sources"][0]["id"]
    );
}

#[test]
fn analytics_embeddings_cli_rejects_empty_input_before_models() {
    let directory = tempfile::tempdir().unwrap();
    let config = directory.path().join("config.toml");
    std::fs::write(&config, "version=1\nproviders={}\n").unwrap();
    let output = Command::cargo_bin("mash")
        .unwrap()
        .args([
            "--config",
            config.to_str().unwrap(),
            "query",
            "--analytics-embeddings",
        ])
        .write_stdin(r#"{"texts":[],"device":"cpu"}"#)
        .assert()
        .failure()
        .get_output()
        .stderr
        .clone();
    let result: serde_json::Value = serde_json::from_slice(&output).unwrap();
    assert_eq!(result["error"]["kind"], "usage");
    assert!(
        result["error"]["message"]
            .as_str()
            .unwrap()
            .contains("nonempty texts")
    );
}

#[test]
fn analytics_scope_cli_reads_all_roles_and_bounded_selection() {
    let directory = tempfile::tempdir().unwrap();
    let database = directory.path().join("silver.sqlite3");
    let config = directory.path().join("config.toml");
    std::fs::write(&config, "version=1\nproviders={}\n").unwrap();
    let storage = mash_app::storage::Storage::open(&database).unwrap();
    storage.connection.execute_batch("INSERT INTO chats(id,provider,title) VALUES('chat','codex','Example');
        INSERT INTO messages(id,chat_id,ordinal,role,content_packed,created_at) VALUES
        ('user-message','chat',0,'user','hello',100),('tool-message','chat',1,'tool','output',101);").unwrap();
    let output = Command::cargo_bin("mash")
        .unwrap()
        .args([
            "--config",
            config.to_str().unwrap(),
            "--db",
            database.to_str().unwrap(),
            "query",
            "--analytics-scope",
        ])
        .write_stdin(r#"{"start":101,"end":102}"#)
        .assert()
        .success()
        .get_output()
        .stdout
        .clone();
    let result: serde_json::Value = serde_json::from_slice(&output).unwrap();
    assert_eq!(result["messages"].as_array().unwrap().len(), 1);
    assert_eq!(result["messages"][0]["role"], "tool");
    assert_eq!(result["scope"]["start"], 101);
}

#[test]
fn analytics_source_cli_reads_complete_silver_without_models() {
    let directory = tempfile::tempdir().unwrap();
    let database = directory.path().join("silver.sqlite3");
    let config = directory.path().join("config.toml");
    std::fs::write(&config, "version=1\nproviders={}\n").unwrap();
    let storage = mash_app::storage::Storage::open(&database).unwrap();
    storage.connection.execute_batch("INSERT INTO chats(id,provider,title) VALUES('chat','codex','Example');
        INSERT INTO messages(id,chat_id,ordinal,role,content_packed) VALUES('message','chat',0,'user','hello');").unwrap();
    let base = [
        "--config",
        config.to_str().unwrap(),
        "--db",
        database.to_str().unwrap(),
    ];
    let result = run_json(&[base.as_slice(), &["query", "--analytics-source"]].concat());
    assert_eq!(result["format_version"], 1);
    assert_eq!(result["chats"].as_array().unwrap().len(), 1);
    assert_eq!(result["messages"][0]["content"], "hello");
    for conflicting in [
        vec!["--sql", "SELECT 1"],
        vec!["--limit", "1"],
        vec!["--request", "{}"],
    ] {
        Command::cargo_bin("mash")
            .unwrap()
            .args(base)
            .args(["query", "--analytics-source"])
            .args(conflicting)
            .assert()
            .failure();
    }
}
