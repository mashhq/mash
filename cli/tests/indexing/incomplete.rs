use super::*;

fn output(fixture: &Fixture) -> std::process::Output {
    fixture
        .command(&["index"])
        .timeout(HANG_GUARD)
        .output()
        .unwrap()
}

fn certificate(status: &Value) -> &Value {
    &status["history"]["nodes"][0]["source_coverage"]
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn incomplete_index_progress_matches_exit_status_and_recovers_after_source_repair() {
    let fixture = Fixture::new().await;
    let root = fixture.path().join("claude");
    std::fs::create_dir(&root).unwrap();
    let malformed = root.join("broken.jsonl");
    let corrupt = "\n{\"sessionId\":[\"PRIVATE-CLI-RECORD-CANARY\"]}\n";
    std::fs::write(&malformed, corrupt).unwrap();
    fixture.provider(Provider::ClaudeCode, &root);
    for (phase, exit_code, malformed_records) in [
        ("incomplete", 9, 1),
        ("complete", 0, 0),
        ("incomplete", 9, 1),
    ] {
        let result = output(&fixture);
        assert_eq!(result.status.code(), Some(exit_code), "{result:?}");
        let summary: Value = serde_json::from_slice(&result.stdout).unwrap();
        assert_eq!(summary["malformed_records"], malformed_records);
        assert_eq!(summary["rejected_sources"], malformed_records);
        let status = fixture.json(&["status"]);
        let certificate = certificate(&status);
        assert_eq!(
            certificate["interpretation_version"],
            mash_ingest::certificate::SHARED_INTERPRETATION
        );
        assert_eq!(certificate["rejected_sources"], malformed_records);
        assert_eq!(certificate["completeness"], phase);
        assert!(!String::from_utf8_lossy(&result.stdout).contains("PRIVATE-CLI-RECORD-CANARY"));
        assert!(!String::from_utf8_lossy(&result.stderr).contains("PRIVATE-CLI-RECORD-CANARY"));
        let events: Vec<Value> = result
            .stderr
            .split(|byte| *byte == b'\n')
            .filter(|line| !line.is_empty())
            .map(|line| serde_json::from_slice(line).unwrap())
            .collect();
        let terminal: Vec<_> = events
            .iter()
            .filter(|event| matches!(event["phase"].as_str(), Some("complete" | "incomplete")))
            .collect();
        assert_eq!(terminal.len(), 1);
        assert_eq!(terminal[0]["phase"], phase);
        assert_eq!(terminal[0]["malformed_records"], malformed_records);
        assert_eq!(
            terminal[0]["eta_seconds"],
            if exit_code == 0 {
                serde_json::json!(0)
            } else {
                Value::Null
            }
        );
        assert_eq!(
            terminal[0]["record_diagnostics"],
            summary["record_diagnostics"]
        );
        let samples = summary["record_diagnostics"]["samples"].as_array().unwrap();
        assert_eq!(samples.len(), usize::try_from(malformed_records).unwrap());
        if malformed_records > 0 {
            assert_eq!(samples[0]["source"], serde_json::json!(malformed));
            assert_eq!(samples[0]["provider"], "claude-code");
            assert_eq!(samples[0]["line"], 2);
            assert_eq!(samples[0]["category"], "data");
            std::fs::remove_file(&malformed).unwrap();
        } else {
            std::fs::write(&malformed, corrupt).unwrap();
        }
    }
    fixture.cleanup().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn rejected_source_preserves_cli_search_and_reports_incomplete_coverage() {
    let fixture = Fixture::new().await;
    let root = source(&fixture);
    let broken = root.join("broken.jsonl");
    let corrupt = b"{\"type\":\"response_item\",\"payload\":";
    std::fs::write(&broken, corrupt).unwrap();
    for _ in 0..2 {
        let result = output(&fixture);
        assert_eq!(result.status.code(), Some(9), "{result:?}");
        let indexed: Value = serde_json::from_slice(&result.stdout).unwrap();
        assert_eq!(indexed["rejected_sources"], 1);
        let status = fixture.json(&["status"]);
        assert_eq!(certificate(&status)["completeness"], "incomplete");
        assert_eq!(certificate(&status)["rejected_sources"], 1);
        assert_eq!(status["ready"], true);
        let results = fixture.json(&["search", "needle", "--unit", "messages"]);
        assert_eq!(results["results"].as_array().unwrap().len(), 1);
        let warnings = results["freshness_warnings"].as_array().unwrap();
        assert_eq!(warnings.len(), 1);
        let warning = warnings[0].as_str().unwrap();
        assert!(
            warning.contains("1 rejected sources") && warning.contains("mash index"),
            "{warning}"
        );
        assert_eq!(std::fs::read(&broken).unwrap(), corrupt);
    }
    fixture.configure(|configuration| {
        configuration["views"]["query"]
            .as_table_mut()
            .unwrap()
            .insert("freshness_warnings".into(), false.into());
    });
    assert!(
        fixture
            .json(&["search", "needle"])
            .get("freshness_warnings")
            .is_none()
    );
    assert!(!fixture.path().join("absent-models").exists());
    fixture.cleanup().await;
}
