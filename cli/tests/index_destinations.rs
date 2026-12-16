use super::service::Fixture;
use super::*;
use mash_model::provider::Provider;

mod recipe;

fn write_copy(path: &Path, branch: Option<&str>) {
    let mut rows = vec![serde_json::json!({
        "type":"user", "sessionId":"claude-session", "uuid":"common",
        "parentUuid":null, "message":{"role":"user","content":"common sentinel"}
    })];
    if let Some(branch) = branch {
        rows.extend([
            serde_json::json!({"type":"user","sessionId":"claude-session","uuid":branch,"parentUuid":"common","message":{"role":"user","content":format!("{branch} sentinel")}}),
            serde_json::json!({"type":"user","sessionId":"claude-session","uuid":"common","parentUuid":null,"message":{"role":"user","content":"common sentinel"}}),
            serde_json::json!({"type":"user","sessionId":"claude-session","uuid":branch,"parentUuid":null,"message":{"role":"user","content":format!("{branch} sentinel")}}),
            serde_json::json!({"type":"system","subtype":"stop_hook_summary","uuid":"hook","parentUuid":branch}),
            serde_json::json!({"type":"system","subtype":"compact_boundary","uuid":"boundary","parentUuid":null,"logicalParentUuid":"hook","compactMetadata":{"preservedSegment":{"tailUuid":"hook"}}}),
        ]);
    }
    std::fs::write(
        path,
        rows.into_iter()
            .map(|row| row.to_string())
            .collect::<Vec<_>>()
            .join("\n"),
    )
    .unwrap();
}

async fn check_copies(fixture: &Fixture, messages: u64) {
    eprintln!("checking copied source reconciliation, expected {messages} messages");
    fixture.json(&["index", "--all-history"]);
    let status = fixture.json(&["status"]);
    let node = &status["history"]["nodes"][0];
    assert_eq!(node["messages"], messages);
    assert_eq!(node["source_coverage"]["completeness"], "complete");
    assert_eq!(node["source_coverage"]["rejected_sources"], 0);
    assert_eq!(
        node["source_coverage"]["interpretation_version"],
        mash_ingest::certificate::SHARED_INTERPRETATION
    );
    let history = fixture
        .service
        .store
        .history()
        .chat_messages(&fixture.service.identity, "claude-session")
        .await
        .unwrap();
    assert_eq!(history.len() as u64, messages);
    for row in history {
        let viewed = fixture.json(&["view", &row.id, "--context", "0"]);
        assert_eq!(viewed["messages"][0]["content"], row.content);
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn claude_copies_reconcile_through_cli_and_preserve_durable_forget() {
    let fixture = Fixture::new().await;
    let root = fixture.path().join("claude");
    std::fs::create_dir(&root).unwrap();
    fixture.provider(Provider::ClaudeCode, &root);
    let first = root.join("session.jsonl");
    let second = root.join("copy.jsonl");
    std::fs::write(root.join("journal.jsonl"), "{\"type\":\"started\",\"agentId\":\"alpha\"}\n{\"type\":\"result\",\"agentId\":\"beta\"}\n").unwrap();
    write_copy(&first, None);
    write_copy(&second, None);
    check_copies(&fixture, 1).await;
    check_copies(&fixture, 1).await;
    write_copy(&second, Some("right"));
    check_copies(&fixture, 2).await;
    write_copy(&first, Some("left"));
    check_copies(&fixture, 3).await;
    write_copy(&second, None);
    check_copies(&fixture, 2).await;
    write_copy(&second, Some("right"));
    check_copies(&fixture, 3).await;
    std::fs::remove_file(&first).unwrap();
    check_copies(&fixture, 2).await;
    check_copies(&fixture, 2).await;
    write_copy(&first, None);
    check_copies(&fixture, 2).await;
    std::fs::remove_file(&second).unwrap();
    check_copies(&fixture, 1).await;
    check_copies(&fixture, 1).await;
    std::fs::write(&first, "").unwrap();
    check_copies(&fixture, 0).await;
    write_copy(&first, None);
    check_copies(&fixture, 1).await;
    assert_eq!(
        fixture.json(&["forget", "claude-session"])["forgotten"],
        true
    );
    check_copies(&fixture, 0).await;
    write_copy(&first, Some("after-forget"));
    check_copies(&fixture, 0).await;
    check_copies(&fixture, 0).await;
    std::fs::remove_file(&first).unwrap();
    check_copies(&fixture, 0).await;
    assert!(!fixture.path().join("absent-models").exists());
    fixture.cleanup().await;
}
