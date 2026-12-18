use super::{Value, error_kind, service::Fixture};
use mash_model::provider::Provider;

/// Three native chats, two of which mention the search terms.
pub(super) async fn indexed() -> Fixture {
    let fixture = Fixture::new().await;
    // Both streaming and Raycast verify the detailed SQLite traces.
    fixture.keep_usage_local();
    let root = fixture.path().join("claude");
    std::fs::create_dir(&root).unwrap();
    for (session, text) in [
        ("first", "invoice exports time out for large accounts"),
        ("second", "a queue for invoice exports in postgres"),
        ("third", "nothing to do with the question"),
    ] {
        std::fs::write(
            root.join(format!("{session}.jsonl")),
            serde_json::to_vec(&serde_json::json!({
                "type": "user", "sessionId": session, "uuid": format!("{session}-message"),
                "message": {"role": "user", "content": text}
            }))
            .unwrap(),
        )
        .unwrap();
    }
    fixture.provider(Provider::ClaudeCode, &root);
    fixture.json(&["index"]);
    fixture
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn stream_reports_service_results_and_preserves_machine_scopes() {
    let fixture = indexed().await;
    let lines = |extra: &[&str]| -> Vec<Value> {
        let output = fixture
            .command(&[&["search", "invoice exports", "--stream"][..], extra].concat())
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        String::from_utf8(output.stdout)
            .unwrap()
            .lines()
            .map(|line| serde_json::from_str(line).expect("each line is one JSON update"))
            .collect()
    };
    for extra in [
        &["--live"][..],
        &[][..],
        &["--scope", "local"][..],
        &["--scope", "node:machine"][..],
    ] {
        let updates = lines(extra);
        assert_eq!(updates.len(), 1, "{updates:?}");
        let last = &updates[0];
        assert_eq!(last["done"], true);
        assert_eq!(last["local_node"], "machine");
        assert_eq!(last["sources"][0]["label"], "Mash service");
        assert_eq!(last["sources"][0]["state"], "done");
        assert_eq!(last["sources"][0]["count"], 2);
        let chats: Vec<&str> = last["results"]
            .as_array()
            .unwrap()
            .iter()
            .map(|row| row["chat_id"].as_str().unwrap())
            .collect();
        assert_eq!(chats.len(), 2, "{chats:?}");
        assert!(!chats.contains(&"third"));
    }
    let usage = fixture.json(&["usage", "on"]);
    let connection = rusqlite::Connection::open(usage["path"].as_str().unwrap()).unwrap();
    let counts: Vec<Option<i64>> = connection
        .prepare("SELECT result_count FROM calls WHERE tool = 'search' ORDER BY id")
        .unwrap()
        .query_map([], |row| row.get::<_, Option<i64>>(0))
        .unwrap()
        .map(Result::unwrap)
        .collect();
    assert_eq!(counts, vec![Some(2); 4]);
    fixture.cleanup().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn stream_rejects_an_unknown_scope_and_needs_stream_for_scope() {
    let fixture = Fixture::new().await;
    let output = fixture
        .command(&["search", "x", "--stream", "--scope", "everywhere"])
        .output()
        .unwrap();
    assert_eq!(error_kind(&output), "usage");
    assert!(String::from_utf8_lossy(&output.stderr).contains("local, all or node:"));
    let output = fixture
        .command(&["search", "x", "--scope", "local"])
        .output()
        .unwrap();
    assert_eq!(error_kind(&output), "usage");
    fixture.cleanup().await;
}
