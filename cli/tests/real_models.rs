use super::service::Fixture;
use super::*;

fn search(fixture: &Fixture, models: &Path, arguments: &[&str]) -> Value {
    let output = Command::from_std(fixture.process_with_models(arguments, models))
        .timeout(HANG_GUARD)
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
#[ignore = "requires installed MASH_TEST_MODELS_DIR and disposable PostgreSQL/Qdrant"]
async fn real_models_index_and_run_hybrid_search() {
    let models = std::path::PathBuf::from(std::env::var_os("MASH_TEST_MODELS_DIR").unwrap());
    let fixture = Fixture::with_models(&models).await;
    let claude = fixture.path().join("claude");
    std::fs::create_dir(&claude).unwrap();
    std::fs::write(claude.join("session.jsonl"), concat!(
        r#"{"type":"user","sessionId":"hybrid","uuid":"m1","message":{"role":"user","content":"repair authentication credentials"}}"#, "\n",
        r#"{"type":"assistant","sessionId":"hybrid","uuid":"m2","parentUuid":"m1","message":{"role":"assistant","content":[{"type":"text","text":"refresh the login token"},{"type":"tool_result","content":"private-output-marker"}]}}"#, "\n"
    )).unwrap();
    fixture.provider(mash_model::provider::Provider::ClaudeCode, &claude);
    let indexed = fixture.json(&["index", "--full"]);
    assert_eq!(indexed["uploaded_sources"], 1);
    assert_eq!(indexed["rejected_sources"], 0);
    assert!(indexed["total_milliseconds"].is_u64());
    let status = fixture.json(&["status"]);
    assert_eq!(status["ready"], true);
    assert_eq!(status["history"]["nodes"][0]["views_current"], true);
    assert_eq!(status["history"]["nodes"][0]["messages"], 2);
    let head = fixture
        .service
        .store
        .history()
        .head(&fixture.service.identity)
        .await
        .unwrap()
        .unwrap();
    // Search continues from canonical history after the agent source disappears.
    std::fs::remove_dir_all(claude).unwrap();
    for unit in ["chats", "messages"] {
        for (query, expected) in [("login token", 1), ("private-output-marker", 0)] {
            let result =
                fixture.json(&["search", query, "--intent", "exact-mention", "--unit", unit]);
            assert_eq!(result["realized_mode"], "lexical");
            assert_eq!(result["results"].as_array().unwrap().len(), expected);
        }
    }
    assert!(!fixture.path().join("absent-models").exists());
    assert_scoped_message_search(&fixture, &models);
    assert_thread_search_and_view(&fixture, &models);
    assert_query_defaults(&fixture, &models);
    assert_ranking_defaults(&fixture, &models);
    let after = fixture
        .service
        .store
        .history()
        .head(&fixture.service.identity)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(head.revision, after.revision);
    fixture.cleanup().await;
}

fn assert_scoped_message_search(fixture: &Fixture, models: &Path) {
    let catalog = fixture.json(&["list-chats", "--provider", "claude-code"]);
    assert_eq!(catalog["chats"][0]["chat_id"], "hybrid");
    let found = search(
        fixture,
        models,
        &[
            "search",
            "authentication",
            "--intent",
            "related-discussion",
            "--unit",
            "messages",
            "--provider",
            "claude-code",
            "--chat",
            "hybrid",
        ],
    );
    assert_eq!(found["realized_mode"], "hybrid");
    assert!(found.get("fallback_mode").is_none());
    assert!(found.get("fallback_reason").is_none());
    for score in ["lexical_score", "semantic_score", "rerank_score"] {
        assert!(found["results"][0][score].is_number(), "{found}");
    }
    assert!(found["results"].as_array().unwrap().iter().any(|result| {
        result["content"]
            .as_str()
            .unwrap()
            .contains("authentication credentials")
    }));
}

fn assert_thread_search_and_view(fixture: &Fixture, models: &Path) {
    let threads = search(
        fixture,
        models,
        &[
            "search",
            "authentication",
            "--intent",
            "related-discussion",
            "--limit",
            "1",
        ],
    );
    assert_eq!(threads["unit"], "chats");
    let results = threads["results"].as_array().unwrap();
    assert_eq!(results.len(), 1);
    assert_eq!(results[0]["chat_id"], "hybrid");
    let matches = results[0]["matches"].as_array().unwrap();
    assert_eq!(matches.len(), 2);
    assert!(
        matches[0]["rerank_score"].as_f64().unwrap()
            >= matches[1]["rerank_score"].as_f64().unwrap()
    );
    let context = fixture.json(&[
        "view",
        matches[0]["message_id"].as_str().unwrap(),
        "--context",
        "1",
    ]);
    assert_eq!(context["messages"].as_array().unwrap().len(), 2);
}

fn assert_query_defaults(fixture: &Fixture, models: &Path) {
    let config = fixture.path().join("node.toml");
    let original = std::fs::read_to_string(&config).unwrap();
    let mut fusion_score = None;
    for (unit, limit, weight, override_weight) in [
        ("messages", 1, 1, None),
        ("messages", 1, 4, None),
        ("messages", 1, 4, Some(2)),
        ("messages", 1, 4, None),
        ("chats", 3, 1, None),
        ("chats", 3, 4, Some(2)),
    ] {
        fixture.configure(|configuration| {
            configuration["views"]["query"] = toml::Value::try_from(toml::toml! {
                unit = unit
                limit = limit
                [fusion]
                lexical_weight = weight
                semantic_weight = weight
            })
            .unwrap();
        });
        let weight_text = override_weight.unwrap_or(weight).to_string();
        let mut arguments = vec!["search", "authentication", "--intent", "related-discussion"];
        if override_weight.is_some() {
            arguments.extend([
                "--lexical-weight",
                &weight_text,
                "--semantic-weight",
                &weight_text,
                "--diagnostics",
            ]);
        }
        let found = search(fixture, models, &arguments);
        assert_eq!(found["unit"], unit);
        let results = found["results"].as_array().unwrap();
        assert_ne!(results.as_slice(), &[] as &[Value]);
        assert!(results.len() <= usize::try_from(limit).unwrap());
        if let Some(weight) = override_weight {
            let diagnostics = &found["diagnostics"];
            assert_eq!(diagnostics["policy_version"], 1);
            assert_eq!(diagnostics["fusion"]["lexical_weight"], weight);
            assert_eq!(diagnostics["limit"], limit);
            assert_eq!(diagnostics["unit"], unit);
            assert_eq!(diagnostics["returned_results"], results.len());
            assert!(diagnostics["elapsed_ms"].is_u64());
            let stages = diagnostics["stages"].as_array().unwrap();
            assert!(stages.len() <= 8);
            for name in ["shared-candidates", "embed", "rerank", "fusion"] {
                let stage = stages.iter().find(|stage| stage["stage"] == name).unwrap();
                assert_eq!(stage["calls"], stage["completed_calls"]);
                assert!(stage["items_out"].is_u64());
            }
        } else {
            assert!(found.get("diagnostics").is_none());
        }
        if unit == "messages" {
            let score = results[0]["fusion_score"].as_f64().unwrap();
            if weight == 1 {
                fusion_score = Some(score);
            } else {
                let expected = f64::from(override_weight.unwrap_or(weight));
                assert!((score - fusion_score.unwrap() * expected).abs() < 1e-6);
            }
        }
    }
    std::fs::write(config, original).unwrap();
}

fn assert_ranking_defaults(fixture: &Fixture, models: &Path) {
    let config = fixture.path().join("node.toml");
    let original = std::fs::read_to_string(&config).unwrap();
    for (ranking, override_ranking, expected) in [
        ("contextual-rerank", None, "contextual-rerank"),
        ("contextual-rerank", Some("fusion"), "fusion"),
        ("contextual-rerank", None, "contextual-rerank"),
        ("fusion", Some("contextual-rerank"), "contextual-rerank"),
        ("fusion", None, "fusion"),
    ] {
        fixture.configure(|configuration| {
            configuration["views"]["query"] =
                toml::Value::try_from(toml::toml! { ranking = ranking }).unwrap();
        });
        for unit in ["chats", "messages"] {
            let mut arguments = vec![
                "search",
                "authentication",
                "--intent",
                "related-discussion",
                "--unit",
                unit,
                "--diagnostics",
            ];
            if let Some(ranking) = override_ranking {
                arguments.extend(["--ranking", ranking]);
            }
            let found = search(fixture, models, &arguments);
            assert_ne!(
                found["results"].as_array().unwrap().as_slice(),
                &[] as &[Value]
            );
            assert_eq!(found["diagnostics"]["ranking"], expected);
            let stages = found["diagnostics"]["stages"].as_array().unwrap();
            assert!(stages.iter().any(|stage| stage["stage"] == "embed"));
            assert_eq!(
                stages.iter().any(|stage| stage["stage"] == "rerank"),
                expected == "contextual-rerank"
            );
            if let Some(stage) = stages.iter().find(|stage| stage["stage"] == "rerank") {
                assert_eq!(stage["reranker_engine"], "cpu");
            }
        }
    }
    std::fs::write(config, original).unwrap();
}
