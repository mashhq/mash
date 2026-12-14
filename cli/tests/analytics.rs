use super::*;
use mash_model::{
    message_context::MessageContext, provider::Provider, role::Role, tools::Activity,
};
use mash_server::test_support::Service;
use mash_silver::{Chat, NormalizedMessage, SourceIdentity};
use serde_json::json;

async fn fixture() -> (tempfile::TempDir, Service) {
    let directory = tempfile::tempdir().unwrap();
    let service = Service::start(directory.path()).await;
    std::fs::write(directory.path().join("node.toml"), service.configuration()).unwrap();
    let messages = [
        ("user-message", Role::User, "hello", Some(100)),
        ("tool-message", Role::Tool, "output", Some(101)),
        ("assistant-message", Role::Assistant, "reply", None),
    ]
    .into_iter()
    .enumerate()
    .map(
        |(ordinal, (id, role, content, created_at))| NormalizedMessage {
            source: None,
            id: id.into(),
            ordinal: i64::try_from(ordinal).unwrap(),
            context: MessageContext::Linear,
            dialogue_text: (role == Role::Tool).then(String::new),
            role,
            content: content.into(),
            created_at,
            attachments: Vec::new(),
            tools: Activity::default(),
            origin: mash_model::message_origin::MessageOrigin::Person,
        },
    )
    .collect::<Vec<_>>();
    service
        .seed(&Chat {
            id: "chat".into(),
            provider: Provider::Codex,
            source: SourceIdentity::file("analytics-fixture"),
            claude_lineage: None,
            origin: mash_silver::subagent::Origin::default(),
            title_origin: None,
            timestamp_origins: None,
            project: None,
            repository: None,
            title: Some("Example".into()),
            created_at: Some(100),
            updated_at: Some(101),
            messages: messages.into(),
        })
        .await;
    (directory, service)
}

fn command(directory: &Path) -> Command {
    let mut command = Command::cargo_bin("mash").unwrap();
    command
        .arg("--config")
        .arg(directory.join("node.toml"))
        .arg("--models-dir")
        .arg(directory.join("absent-models"));
    command
}

fn insights(directory: &Path, request: &Value) -> Value {
    let output = command(directory)
        .args(["query", "--insights-request"])
        .write_stdin(serde_json::to_string(request).unwrap())
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    serde_json::from_slice(&output.stdout).unwrap()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn analytics_cli_queries_postgres_with_bounded_read_only_results() {
    let (directory, service) = fixture().await;
    let result = insights(
        directory.path(),
        &json!({
            "operation":"query",
            "sql":"SELECT count(*) AS prompts FROM messages WHERE role=$role",
            "parameters":{"role":"user"}
        }),
    );
    assert_eq!(result["rows"], json!([[1]]));
    assert_eq!(result["truncated"], false);
    assert_ne!(
        result["provenance"]["source_revision"].as_str().unwrap(),
        ""
    );
    let limited = command(directory.path())
        .args([
            "query",
            "--sql",
            "SELECT id FROM messages ORDER BY id",
            "--limit",
            "1",
        ])
        .output()
        .unwrap();
    assert!(limited.status.success());
    let limited: Value = serde_json::from_slice(&limited.stdout).unwrap();
    assert_eq!(limited["rows"].as_array().unwrap().len(), 1);
    assert_eq!(limited["truncated"], true);
    for sql in ["DELETE FROM messages", "SELECT * FROM mash.messages"] {
        let rejected = command(directory.path())
            .args(["query", "--sql", sql])
            .output()
            .unwrap();
        assert!(!rejected.status.success());
    }
    let rejected = command(directory.path())
        .args([
            "query",
            "--sql",
            "SELECT count(*) FROM messages",
            "--node",
            "other",
        ])
        .output()
        .unwrap();
    assert!(!rejected.status.success());
    let after = insights(
        directory.path(),
        &json!({
            "operation":"query", "sql":"SELECT count(*) FROM messages"
        }),
    );
    assert_eq!(after["rows"], json!([[3]]));
    assert!(!directory.path().join("absent-models").exists());
    service.cleanup().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn analytics_selected_cli_reads_dialogue_and_preserves_chat_identity() {
    let (directory, service) = fixture().await;
    let result = insights(
        directory.path(),
        &json!({
            "operation":"source", "selection":{"text":"user"}
        }),
    );
    assert_eq!(result["chats"][0]["id"], "chat");
    assert_eq!(result["messages"].as_array().unwrap().len(), 1);
    assert_eq!(result["messages"][0]["id"], "user-message");
    assert_eq!(result["messages"][0]["content"], "hello");
    assert_eq!(
        result["messages"][0]["source_id"],
        result["sources"][0]["id"]
    );
    let selected = insights(
        directory.path(),
        &json!({
            "operation":"source", "selection":{"start":101,"end":102}
        }),
    );
    assert_eq!(selected["messages"].as_array().unwrap().len(), 1);
    assert_eq!(selected["messages"][0]["id"], "tool-message");
    assert_eq!(selected["messages"][0]["role"], "tool");
    assert_eq!(selected["scope"]["start"], 101);
    assert_eq!(selected["excluded_undated_messages"], 1);
    assert_eq!(selected["source_revision"], result["source_revision"]);
    service.cleanup().await;
}

#[test]
fn analytics_embeddings_cli_rejects_empty_input_before_models() {
    let directory = tempfile::tempdir().unwrap();
    std::fs::write(
        directory.path().join("node.toml"),
        "version=1\nproviders={}\n",
    )
    .unwrap();
    let output = command(directory.path())
        .args(["query", "--insights-request"])
        .write_stdin(r#"{"operation":"embeddings","texts":[],"device":"cpu"}"#)
        .output()
        .unwrap();
    assert!(!output.status.success());
    let result: Value = serde_json::from_slice(&output.stderr).unwrap();
    assert_eq!(result["error"]["kind"], "usage");
    assert!(
        result["error"]["message"]
            .as_str()
            .unwrap()
            .contains("nonempty texts")
    );
    assert!(!directory.path().join("absent-models").exists());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn analytics_source_cli_reads_complete_service_history_without_models() {
    let (directory, service) = fixture().await;
    let result = insights(directory.path(), &json!({"operation":"source"}));
    assert_eq!(result["format_version"], 1);
    assert_eq!(result["chats"].as_array().unwrap().len(), 1);
    assert_eq!(result["messages"].as_array().unwrap().len(), 3);
    assert_eq!(result["messages"][0]["content"], "hello");
    let revision = insights(directory.path(), &json!({"operation":"revision"}));
    assert_eq!(result["source_revision"], revision["source_revision"]);
    for conflicting in [
        vec!["--sql", "SELECT 1"],
        vec!["--limit", "1"],
        vec!["--request", "{}"],
        vec!["--node", "machine"],
    ] {
        let output = command(directory.path())
            .args(["query", "--insights-request"])
            .args(conflicting)
            .write_stdin(r#"{"operation":"source"}"#)
            .output()
            .unwrap();
        assert_eq!(error_kind(&output), "usage");
    }
    assert!(!directory.path().join("absent-models").exists());
    service.cleanup().await;
}

#[test]
fn analytics_cli_rejects_retired_snapshot_flags() {
    for flag in [
        "--analytics-plan",
        "--analytics-source",
        "--analytics-selection",
        "--analytics-scope",
        "--analytics-embeddings",
    ] {
        let output = Command::cargo_bin("mash")
            .unwrap()
            .args(["query", flag])
            .output()
            .unwrap();
        assert_eq!(output.status.code(), Some(2));
        assert_eq!(error_kind(&output), "usage");
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn analytics_cli_explains_a_query_mistake_as_a_final_usage_error() {
    let (directory, service) = fixture().await;
    for (sql, expected) in [
        (
            "select provider from chats",
            vec![
                "column \"provider\" does not exist (line 1, column 8)",
                "chats has columns: source_id, id, agent,",
            ],
        ),
        (
            "SELECT created_at FROM chats",
            vec!["created_at is a column of messages, turns", "started_at"],
        ),
        ("SELECT 1 / 0", vec!["division by zero"]),
    ] {
        let output = command(directory.path())
            .args(["query", "--sql", sql])
            .output()
            .unwrap();
        assert_eq!(output.status.code(), Some(2), "{sql}");
        let error: Value = serde_json::from_slice(&output.stderr).unwrap();
        assert_eq!(error["error"]["kind"], "usage", "{sql}: {error}");
        assert_eq!(error["error"]["retryable"], false, "{sql}");
        let message = error["error"]["message"].as_str().unwrap();
        for part in expected {
            assert!(message.contains(part), "{sql}: {message}");
        }
        assert!(!message.contains("mash_query"), "{message}");
    }
    service.cleanup().await;
}
