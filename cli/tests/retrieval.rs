use super::service::Fixture;
use super::*;
use mash_model::provider::Provider;

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn exact_cli_thread_excerpts_show_the_literal_and_preserve_canonical_view() {
    let fixture = Fixture::new().await;
    let root = fixture.path().join("claude");
    std::fs::create_dir(&root).unwrap();
    let content = format!("gift {} (IF) {}", "🦀 ".repeat(1200), "界".repeat(1200));
    std::fs::write(
        root.join("thread.jsonl"),
        serde_json::to_vec(&serde_json::json!({
            "type":"user", "sessionId":"thread", "uuid":"message",
            "message":{"role":"user","content":content}
        }))
        .unwrap(),
    )
    .unwrap();
    fixture.provider(Provider::ClaudeCode, &root);
    fixture.json(&["index"]);
    std::fs::remove_dir_all(root).unwrap();
    let before = fixture
        .service
        .store
        .history()
        .head(&fixture.service.identity)
        .await
        .unwrap()
        .unwrap();

    let response = fixture.json(&["search", "if"]);
    let anchor = &response["results"][0]["matches"][0];
    let snippet = anchor["snippet"].as_str().unwrap();
    assert!(snippet.contains("(IF)"));
    assert!(!snippet.contains("gift"));
    let start = usize::try_from(anchor["projection_span"]["start_char"].as_u64().unwrap()).unwrap();
    let end = usize::try_from(anchor["projection_span"]["end_char"].as_u64().unwrap()).unwrap();
    // This fixture's faithful user projection equals its canonical text.
    let excerpt: String = content.chars().skip(start).take(end - start).collect();
    assert_eq!(snippet, format!("…{excerpt}…"));
    let viewed = fixture.json(&[
        "view",
        anchor["message_id"].as_str().unwrap(),
        "--context",
        "0",
    ]);
    assert_eq!(viewed["messages"][0]["content"], content);
    for option in ["--node", "--shared"] {
        let selected = fixture.json(&[
            "view",
            anchor["message_id"].as_str().unwrap(),
            option,
            &fixture.service.identity.node_id,
        ]);
        assert_eq!(selected["messages"], viewed["messages"]);
    }
    assert_eq!(
        fixture.json(&["memory", "--all-machines"]),
        fixture.json(&["memory", "--shared"])
    );
    let diagnosed = fixture.json(&[
        "search",
        "if",
        "--diagnostics",
        "--provider",
        "claude-code",
        "--role",
        "user",
        "--filter",
        r#"{"not":{"project":["private-filter-canary"]}}"#,
    ]);
    assert_eq!(
        diagnosed["diagnostics"]["filter_fields"],
        serde_json::json!(["provider", "role", "project"])
    );
    let stage = diagnosed["diagnostics"]["stages"]
        .as_array()
        .unwrap()
        .iter()
        .find(|stage| stage["stage"] == "shared-candidates")
        .unwrap();
    assert_eq!(stage["filters_before_limit"], true);
    assert_eq!(stage["completed_calls"], 1);
    assert!(
        !serde_json::to_string(&diagnosed["diagnostics"])
            .unwrap()
            .contains("private-filter-canary")
    );
    let after = fixture
        .service
        .store
        .history()
        .head(&fixture.service.identity)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(after.revision, before.revision);
    assert!(!fixture.path().join("absent-models").exists());
    fixture.cleanup().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn cli_search_pages_partition_one_ranked_list() {
    let fixture = Fixture::new().await;
    let root = fixture.path().join("claude");
    std::fs::create_dir(&root).unwrap();
    for thread in 0..5 {
        let lines = (0..3)
            .map(|message| {
                serde_json::to_string(&serde_json::json!({
                    "type":"user", "sessionId":format!("thread-{thread}"),
                    "uuid":format!("message-{thread}-{message}"),
                    "timestamp":format!("2026-01-0{}T00:00:0{message}Z", thread + 1),
                    "message":{"role":"user","content":format!(
                        "pagination sentinel {} in thread {thread} message {message}",
                        "word ".repeat(thread * 3 + message)
                    )}
                }))
                .unwrap()
            })
            .collect::<Vec<_>>();
        std::fs::write(
            root.join(format!("thread-{thread}.jsonl")),
            lines.join("\n") + "\n",
        )
        .unwrap();
    }
    fixture.provider(Provider::ClaudeCode, &root);
    fixture.json(&["index"]);
    let key = |unit: &str, result: &Value| -> Vec<String> {
        let field = if unit == "chats" { "chat_id" } else { "id" };
        result["results"]
            .as_array()
            .unwrap()
            .iter()
            .map(|row| row[field].as_str().unwrap().to_owned())
            .collect()
    };
    for (unit, total) in [("chats", 5), ("messages", 15)] {
        let search = |extra: &[&str]| {
            fixture.json(&[&["search", "sentinel", "--unit", unit][..], extra].concat())
        };
        let whole = search(&["--limit", "50"]);
        assert_eq!(whole["next_offset"], Value::Null);
        let expected = key(unit, &whole);
        assert_eq!(expected.len(), total, "{unit}");
        let mut paged = Vec::new();
        let mut recent = Vec::new();
        let mut offset = 0;
        loop {
            let offset_text = offset.to_string();
            let page = search(&["--limit", "2", "--offset", &offset_text]);
            let mut members = key(unit, &page);
            paged.extend(members.clone());
            // Recency orders only the page; its members are unchanged.
            let mut reordered = key(
                unit,
                &search(&["--limit", "2", "--offset", &offset_text, "--sort", "recent"]),
            );
            reordered.sort();
            members.sort();
            assert_eq!(reordered, members, "{unit} page {offset}");
            recent.extend(reordered);
            let Some(next) = page["next_offset"].as_u64() else {
                break;
            };
            let next = usize::try_from(next).unwrap();
            assert_eq!(next, offset + 2);
            offset = next;
        }
        assert_eq!(paged, expected, "{unit} pages must partition one ranking");
        assert_eq!(offset, (total - 1) / 2 * 2, "{unit} last page");
        recent.sort();
        let mut sorted = expected.clone();
        sorted.sort();
        assert_eq!(recent, sorted);
        // An offset past the results but inside the window is an empty last page.
        let empty = search(&["--offset", "40"]);
        assert_eq!(empty["results"], serde_json::json!([]));
        assert_eq!(empty["next_offset"], Value::Null);
    }
    fixture.cleanup().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn cli_search_pages_outside_the_ranked_window_are_usage_errors() {
    let fixture = Fixture::new().await;
    for page in [
        ["--limit", "0", "--unit", "chats"],
        ["--limit", "201", "--unit", "chats"],
        ["--offset", "200", "--unit", "chats"],
        ["--offset", "50", "--unit", "messages"],
    ] {
        let output = fixture
            .command(&[&["search", "cbioportal"][..], &page].concat())
            .output()
            .unwrap();
        assert_eq!(output.status.code(), Some(2), "{page:?}");
        let error: Value = serde_json::from_slice(&output.stderr).unwrap();
        assert_eq!(error["error"]["kind"], "usage");
        assert!(
            error["error"]["message"]
                .as_str()
                .unwrap()
                .contains("search pages require")
        );
    }
    assert!(
        fixture
            .service
            .store
            .history()
            .head(&fixture.service.identity)
            .await
            .unwrap()
            .is_none()
    );
    fixture.cleanup().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn exact_cli_search_needs_no_models_and_query_defaults_do_not_modify_history() {
    let fixture = Fixture::new().await;
    let result = fixture.json(&["search", "for", "--intent", "exact-mention"]);
    assert_eq!(result["intent"], "exact-mention");
    assert_eq!(result["realized_mode"], "lexical");
    assert_eq!(result["results"], serde_json::json!([]));
    fixture.configure(|configuration| {
        configuration["views"]["query"] = toml::Value::try_from(toml::toml! {
            intent = "exact-mention"
            unit = "messages"
            limit = 3
        })
        .unwrap();
    });
    let result = fixture.json(&["search", "for"]);
    assert_eq!(result["unit"], "messages");
    assert_eq!(result["intent"], "exact-mention");
    assert!(
        fixture
            .service
            .store
            .history()
            .head(&fixture.service.identity)
            .await
            .unwrap()
            .is_none()
    );
    assert!(!fixture.path().join("absent-models").exists());
    fixture.cleanup().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn cli_validates_search_before_accessing_models_or_history() {
    let fixture = Fixture::new().await;
    // An unavailable service proves these inputs fail before network access.
    fixture.configure(|configuration| {
        configuration["server"]["api_url"] = "http://127.0.0.1:9".into();
    });
    for arguments in [
        vec!["search", "cbioportal", "--lexical-weight", "0"],
        vec!["search", "cbioportal", "--fusion-rank-constant", "1001"],
        vec![
            "search",
            "cbioportal",
            "--semantic-weight",
            "4",
            "--intent",
            "exact-mention",
        ],
        vec!["search", "the and of", "--intent", "related-discussion"],
        vec!["search", "cbioportal", "--filter", r#"{"project":[""]}"#],
    ] {
        let output = fixture.command(&arguments).output().unwrap();
        assert_eq!(output.status.code(), Some(2), "{arguments:?}: {output:?}");
        assert_eq!(output.stdout, [] as [u8; 0]);
        assert_eq!(error_kind(&output), "usage");
    }
    assert!(!fixture.path().join("absent-models").exists());
    fixture.cleanup().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn unsupported_language_is_explained_before_model_or_service_access() {
    let fixture = Fixture::new().await;
    fixture.configure(|configuration| {
        configuration["server"]["api_url"] = "http://127.0.0.1:9".into();
    });
    for (query, explanation) in [
        ("wie konfiguriere ich den gemeinsamen Suchindex", "German"),
        (
            "我们更新了身份验证令牌",
            "Search by meaning uses English queries",
        ),
    ] {
        let output = fixture
            .command(&["search", query, "--intent", "related-discussion"])
            .output()
            .unwrap();
        assert_eq!(output.status.code(), Some(2));
        assert_eq!(output.stdout, [] as [u8; 0]);
        let error: Value = serde_json::from_slice(&output.stderr).unwrap();
        assert_eq!(error["error"]["kind"], "usage");
        let message = error["error"]["message"].as_str().unwrap();
        assert!(message.contains(explanation), "{message}");
        assert!(
            message.contains("use word search (exact-mention)"),
            "{message}"
        );
    }
    assert!(!fixture.path().join("absent-models").exists());
    fixture.cleanup().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn missing_or_invalid_query_models_return_typed_errors_without_downloading() {
    let assets = tempfile::tempdir().unwrap();
    let fixture = Fixture::with_models(assets.path()).await;
    let models = fixture.path().join("absent-models");
    for state in ["absent", "invalid-marker", "missing-asset"] {
        match state {
            "invalid-marker" => {
                std::fs::create_dir(&models).unwrap();
                std::fs::write(models.join("installed.json"), "not-json").unwrap();
            }
            "missing-asset" => {
                create_valid_model_marker(&models);
                std::fs::remove_file(models.join("dummy-model")).unwrap();
            }
            _ => {}
        }
        let output = fixture
            .command(&["search", "needle", "--intent", "related-discussion"])
            .output()
            .unwrap();
        assert!(!output.status.success(), "{state}");
        assert_eq!(output.stdout, [] as [u8; 0]);
        let error: Value = serde_json::from_slice(&output.stderr).unwrap();
        assert_eq!(error["error"]["kind"], "model", "{state}: {error}");
        assert_eq!(error["error"]["recommended_action"], "models install");
        if state == "absent" {
            assert!(!models.exists());
        }
    }
    assert!(
        fixture
            .service
            .store
            .history()
            .head(&fixture.service.identity)
            .await
            .unwrap()
            .is_none()
    );
    fixture.cleanup().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn lexical_service_explains_semantic_readiness_before_loading_query_models() {
    let fixture = Fixture::new().await;
    let models = fixture.path().join("absent-models");
    create_valid_model_marker(&models); // Deliberately unusable inference assets.
    let output = fixture
        .command(&["search", "needle", "--intent", "related-discussion"])
        .output()
        .unwrap();
    assert!(!output.status.success());
    assert_eq!(output.stdout, [] as [u8; 0]);
    let error: Value = serde_json::from_slice(&output.stderr).unwrap();
    assert_eq!(error["error"]["kind"], "usage", "{error}");
    assert!(
        error["error"]["message"]
            .as_str()
            .unwrap()
            .contains("word search only"),
        "{error}"
    );
    assert_eq!(
        fixture.json(&["search", "needle"])["results"],
        serde_json::json!([])
    );
    fixture.cleanup().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn view_returns_context_only_canonical_content_without_models() {
    let fixture = Fixture::new().await;
    let root = fixture.path().join("claude");
    std::fs::create_dir(&root).unwrap();
    let lines = [
        serde_json::json!({"type":"assistant","sessionId":"tools","uuid":"call","message":{"role":"assistant","content":[{"type":"tool_use","id":"tool-call","name":"Bash","input":{}}]}}),
        serde_json::json!({"type":"user","sessionId":"tools","uuid":"result","message":{"role":"user","content":[{"type":"tool_result","tool_use_id":"tool-call","content":"canonical tool output"}]}}),
    ];
    std::fs::write(
        root.join("tools.jsonl"),
        lines
            .iter()
            .map(Value::to_string)
            .collect::<Vec<_>>()
            .join("\n"),
    )
    .unwrap();
    fixture.provider(Provider::ClaudeCode, &root);
    fixture.json(&["index"]);
    let chats = fixture.json(&["list-chats"]);
    let first = chats["chats"][0]["lookup"]["view"]["id"].as_str().unwrap();
    let view = fixture.json(&["view", first, "--context", "10"]);
    let tool = view["messages"]
        .as_array()
        .unwrap()
        .iter()
        .find(|message| {
            message["content"]
                .as_str()
                .unwrap()
                .contains("canonical tool output")
        })
        .unwrap();
    let viewed = fixture.json(&["view", tool["id"].as_str().unwrap(), "--context", "0"]);
    assert!(
        viewed["messages"][0]["content"]
            .as_str()
            .unwrap()
            .contains("canonical tool output")
    );
    assert_eq!(
        fixture.json(&["search", "canonical tool output"])["results"],
        serde_json::json!([])
    );
    assert!(!fixture.path().join("absent-models").exists());
    fixture.cleanup().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn exact_search_requires_every_word_and_explains_an_empty_result() {
    let fixture = Fixture::new().await;
    let root = fixture.path().join("claude");
    std::fs::create_dir(&root).unwrap();
    std::fs::write(
        root.join("thread.jsonl"),
        serde_json::to_vec(&serde_json::json!({
            "type":"user", "sessionId":"thread", "uuid":"message",
            "message":{"role":"user","content":"deploy fails with 401 after the token rotation"}
        }))
        .unwrap(),
    )
    .unwrap();
    fixture.provider(Provider::ClaudeCode, &root);
    fixture.json(&["index"]);
    let search = |query: &str| fixture.json(&["search", query]);
    // Both words occur apart and out of order: each is required, not a phrase.
    for query in ["deploy 401", "rotation deploy", "deploy fails"] {
        let found = search(query);
        assert_eq!(found["results"].as_array().unwrap().len(), 1, "{found}");
        assert_eq!(found["intent"], "exact-mention");
        assert_eq!(found["realized_mode"], "lexical");
        assert!(found.get("notice").is_none(), "{found}");
        assert!(found.get("freshness_warnings").is_none(), "{found}");
    }
    let missing = search("deploy nowhere");
    assert_eq!(missing["results"], serde_json::json!([]), "{missing}");
    let notice = missing["notice"].as_str().unwrap();
    assert!(notice.contains("all of these words"), "{notice}");
    assert!(
        notice.contains("For a recent chat on this computer, run `mash index`"),
        "{notice}"
    );
    // Quotes ask for the words together, in order.
    let phrase = search("\"deploy 401\"");
    assert_eq!(phrase["results"], serde_json::json!([]), "{phrase}");
    let notice = phrase["notice"].as_str().unwrap();
    assert!(notice.contains("Remove the quotes"), "{notice}");
    assert_eq!(
        search("\"deploy fails\"")["results"]
            .as_array()
            .unwrap()
            .len(),
        1
    );
    let notice = search("nowhere")["notice"].as_str().unwrap().to_owned();
    assert!(notice.contains("message text"), "{notice}");
    fixture.cleanup().await;
}
