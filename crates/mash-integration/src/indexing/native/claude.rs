use super::*;
use mash_app::message_context::MessageContext;
use std::{fs, io::Write};

fn transcript(path: &Path, session: &str, rows: &[(&str, Option<&str>, &str)]) {
    let text = rows
        .iter()
        .map(|(id, parent, text)| {
            serde_json::json!({
                "type":"user", "sessionId":session, "uuid":id, "parentUuid":parent,
                "message":{"role":"user","content":text},
            })
            .to_string()
        })
        .collect::<Vec<_>>()
        .join("\n");
    fs::write(path, text).unwrap();
}

#[tokio::test]
#[ignore = "requires disposable PostgreSQL and Qdrant via MASH_TEST_* endpoints"]
async fn native_postgres_claude_copies_reconcile_branches_rewinds_and_source_removal() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("sources");
    fs::create_dir(&root).unwrap();
    let a = root.join("a.jsonl");
    let b = root.join("b.jsonl");
    transcript(
        &a,
        "copied-thread",
        &[
            ("root", None, "root sentinel"),
            ("left", Some("root"), "left sentinel"),
        ],
    );
    transcript(
        &b,
        "copied-thread",
        &[
            ("root", None, "root sentinel"),
            ("right", Some("root"), "right sentinel"),
        ],
    );
    let fixture = Fixture::new(dir.path(), Provider::ClaudeCode, &root).await;
    fixture.index().await.unwrap();
    let rows = fixture.rows().await;
    assert_eq!(rows.len(), 3);
    let root_id = rows
        .iter()
        .find(|row| row.content == "root sentinel")
        .unwrap()
        .id
        .clone();
    for row in rows.iter().filter(|row| row.id != root_id) {
        assert_eq!(
            row.context,
            MessageContext::Parent {
                id: root_id.clone()
            }
        );
        let Response::View(context) = mash_app::core::execute(Request {
            paths: fixture.paths.clone(),
            operation: Operation::View {
                id: row.id.clone(),
                context: 10,
                node: None,
            },
        })
        .await
        .unwrap() else {
            panic!("view response")
        };
        assert_eq!(context.messages.len(), 2);
        assert_eq!(context.messages[0].id, root_id);
    }
    assert_eq!(fixture.index().await.unwrap().unchanged_sources, 2);
    transcript(&b, "copied-thread", &[("root", None, "root sentinel")]);
    fixture.index().await.unwrap();
    assert_eq!(fixture.rows().await.len(), 2);
    fs::rename(&a, root.join("renamed.jsonl")).unwrap();
    fixture.index().await.unwrap();
    assert_eq!(fixture.rows().await.len(), 2);
    fs::remove_file(root.join("renamed.jsonl")).unwrap();
    for _ in 0..2 {
        assert_eq!(fixture.index().await.unwrap().unchanged_sources, 1);
        let retained = fixture.rows().await;
        assert_eq!(retained.len(), 1);
        assert_eq!(retained[0].id, root_id);
    }
    fs::write(&b, "").unwrap();
    fixture.index().await.unwrap();
    assert!(fixture.rows().await.is_empty());
    assert_eq!(fixture.index().await.unwrap().unchanged_sources, 1);
    fixture.cleanup().await;
}

#[tokio::test]
#[ignore = "requires disposable PostgreSQL and Qdrant via MASH_TEST_* endpoints"]
async fn native_postgres_claude_rejection_keeps_checkpoint_while_healthy_sources_advance() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("sources");
    fs::create_dir(&root).unwrap();
    let source = root.join("session.jsonl");
    transcript(
        &source,
        "retained",
        &[
            ("first", None, "retained first sentinel"),
            ("second", Some("first"), "retained second sentinel"),
        ],
    );
    let original = fs::read_to_string(&source).unwrap();
    let fixture = Fixture::new(dir.path(), Provider::ClaudeCode, &root).await;
    fixture.index().await.unwrap();
    let checkpoints = fixture.checkpoints();
    fs::write(
        &source,
        format!("{original}\n{{\"sessionId\":[\"PRIVATE-TRACE-RECORD-CANARY\"]}}\n"),
    )
    .unwrap();
    transcript(
        &root.join("healthy.jsonl"),
        "healthy",
        &[("good", None, "healthy source sentinel")],
    );
    let partial = fixture.index().await.unwrap();
    assert_eq!(
        (
            partial.uploaded_sources,
            partial.rejected_sources,
            partial.malformed_records
        ),
        (1, 1, 1)
    );
    assert_eq!(partial.incomplete_scans, 1);
    assert_eq!(partial.record_diagnostics.samples.len(), 1);
    assert_eq!(partial.record_diagnostics.samples[0].source, source);
    let current = fixture.checkpoints();
    for (key, value) in &checkpoints {
        assert_eq!(current.get(key), Some(value));
    }
    let rows = fixture.rows().await;
    assert_eq!(rows.len(), 3);
    assert!(
        rows.iter()
            .any(|row| row.content == "retained second sentinel")
    );
    fs::write(&source, original).unwrap();
    let mut file = fs::OpenOptions::new().append(true).open(&source).unwrap();
    writeln!(file, "\n{}", serde_json::json!({"type":"user","sessionId":"retained","uuid":"third","parentUuid":"second","message":{"role":"user","content":"repaired third sentinel"}})).unwrap();
    assert_eq!(fixture.index().await.unwrap().rejected_sources, 0);
    assert_eq!(fixture.rows().await.len(), 4);
    assert_eq!(fixture.index().await.unwrap().unchanged_sources, 2);
    fixture.cleanup().await;
}

#[tokio::test]
#[ignore = "requires disposable PostgreSQL and Qdrant via MASH_TEST_* endpoints"]
async fn native_postgres_claude_missing_root_never_purges_and_provider_selection_is_scoped() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("claude");
    fs::create_dir(&root).unwrap();
    transcript(
        &root.join("history.jsonl"),
        "retained",
        &[("one", None, "retained sentinel")],
    );
    let fixture = Fixture::new(dir.path(), Provider::ClaudeCode, &root).await;
    fixture.index().await.unwrap();
    let prior = fixture.snapshot().await;
    let checkpoints = fixture.checkpoints();
    fs::rename(&root, dir.path().join("temporarily-away")).unwrap();
    assert!(fixture.index().await.is_err());
    fixture.assert_retained(&prior, &checkpoints).await;
    fs::rename(dir.path().join("temporarily-away"), &root).unwrap();
    let copilot = dir.path().join("events.jsonl");
    mash_ingest::test_support::copilot::write(
        &copilot,
        &mash_ingest::test_support::copilot::fixture(),
    );
    let config = fixture.paths.config.as_ref().unwrap();
    let content = fs::read_to_string(config).unwrap();
    let updated = content.replace(
        &format!("providers={{ claude-code={{roots=[{root:?}]}} }}"),
        &format!("providers={{claude-code={{roots=[{root:?}]}},copilot={{roots=[{copilot:?}]}}}}"),
    );
    assert_ne!(content, updated);
    fs::write(config, updated).unwrap();
    fixture.index().await.unwrap();
    assert_eq!(fixture.rows().await.len(), 13);
    fs::remove_file(root.join("history.jsonl")).unwrap();
    fixture
        .index_with(IndexRequest {
            provider: vec![Provider::Copilot],
            ..Default::default()
        })
        .await
        .unwrap();
    assert_eq!(fixture.rows().await.len(), 13);
    fixture
        .index_with(IndexRequest {
            provider: vec![Provider::ClaudeCode],
            ..Default::default()
        })
        .await
        .unwrap();
    assert_eq!(fixture.rows().await.len(), 12);
    fixture.cleanup().await;
}

#[tokio::test]
#[ignore = "requires disposable PostgreSQL and Qdrant via MASH_TEST_* endpoints"]
async fn native_postgres_claude_conflicting_copy_can_be_repaired_without_poisoning_delivery() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("sources");
    fs::create_dir(&root).unwrap();
    let a = root.join("a.jsonl");
    let b = root.join("b.jsonl");
    transcript(&a, "copied-thread", &[("root", None, "root sentinel")]);
    let fixture = Fixture::new(dir.path(), Provider::ClaudeCode, &root).await;
    fixture.index().await.unwrap();
    let prior = fixture.snapshot().await;
    let checkpoints = fixture.checkpoints();
    transcript(
        &b,
        "copied-thread",
        &[("root", None, "conflicting sentinel")],
    );
    assert!(fixture.index().await.is_err());
    fixture.assert_retained(&prior, &checkpoints).await;
    transcript(
        &b,
        "copied-thread",
        &[
            ("root", None, "root sentinel"),
            ("tail", Some("root"), "repaired sentinel"),
        ],
    );
    fixture.index().await.unwrap();
    assert_eq!(fixture.rows().await.len(), 2);
    assert_eq!(fixture.index().await.unwrap().unchanged_sources, 2);
    fixture.cleanup().await;
}
