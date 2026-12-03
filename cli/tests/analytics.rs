use super::*;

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
