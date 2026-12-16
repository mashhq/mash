use super::*;
use std::{fs, io::Write};

fn sessions(path: &Path, rows: &[(&str, &str, Option<&str>)]) {
    let rows = rows
        .iter()
        .map(|(session, id, parent)| {
            serde_json::json!({
                "type":"user", "sessionId":session, "uuid":id, "parentUuid":parent,
                "message":{"role":"user","content":format!("{id} sentinel")},
            })
            .to_string()
        })
        .collect::<Vec<_>>()
        .join("\n");
    fs::write(path, rows).unwrap();
}

async fn context(fixture: &Fixture, session: &str, id: &str) -> Vec<mash_app::storage::Message> {
    let Response::View(response) = mash_app::core::execute(Request {
        paths: fixture.paths.clone(),
        operation: Operation::View {
            id: mash_ingest::parsers::stable_id("claude-message", &[session, id]),
            context: 10,
            node: None,
        },
    })
    .await
    .unwrap() else {
        panic!("view response")
    };
    response.messages
}

#[tokio::test]
#[ignore = "requires disposable PostgreSQL and Qdrant via MASH_TEST_* endpoints"]
async fn native_postgres_claude_forks_keep_independent_identity_after_copy_removal() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("sources");
    fs::create_dir(&root).unwrap();
    let original = root.join("original.jsonl");
    let fork = root.join("arbitrary-filename.jsonl");
    let copy = root.join("renamed-copy.jsonl");
    sessions(
        &original,
        &[
            ("original", "root", None),
            ("original", "old-tail", Some("root")),
        ],
    );
    sessions(
        &fork,
        &[
            ("original", "root", None),
            ("original", "old-tail", Some("root")),
            ("fork", "new-tail", Some("root")),
        ],
    );
    fs::copy(&fork, &copy).unwrap();
    let fixture = Fixture::new(dir.path(), Provider::ClaudeCode, &root).await;
    fixture.index().await.unwrap();
    assert_eq!(fixture.rows().await.len(), 5);
    let rows = context(&fixture, "fork", "new-tail").await;
    assert_eq!(rows.len(), 2);
    assert_eq!(
        rows[0].id,
        mash_ingest::parsers::stable_id("claude-message", &["fork", "root"])
    );
    assert_ne!(
        rows[0].id,
        mash_ingest::parsers::stable_id("claude-message", &["original", "root"])
    );
    fs::remove_file(&fork).unwrap();
    assert_eq!(fixture.index().await.unwrap().unchanged_sources, 2);
    assert_eq!(context(&fixture, "fork", "new-tail").await.len(), 2);
    fs::remove_file(&copy).unwrap();
    fixture.index().await.unwrap();
    assert_eq!(fixture.rows().await.len(), 2);
    fixture.cleanup().await;
}

#[tokio::test]
#[ignore = "requires disposable PostgreSQL and Qdrant via MASH_TEST_* endpoints"]
async fn native_postgres_claude_compaction_preserves_archived_context_and_checkpointed_survivors() {
    for stop_hook in [false, true] {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("sources");
        fs::create_dir(&root).unwrap();
        let archive = root.join("archive.jsonl");
        let current = root.join("current.jsonl");
        sessions(
            &archive,
            &[
                ("copied-thread", "root", None),
                ("copied-thread", "omitted", Some("root")),
                ("copied-thread", "answer", Some("omitted")),
                ("copied-thread", "tail", Some("answer")),
            ],
        );
        fs::copy(&archive, &current).unwrap();
        let mut file = fs::OpenOptions::new().append(true).open(&current).unwrap();
        for (id, parent) in [("root", None), ("answer", Some("root"))] {
            writeln!(file, "\n{}", serde_json::json!({"type":"user","sessionId":"copied-thread","uuid":id,"parentUuid":parent,"message":{"role":"user","content":format!("{id} sentinel")}})).unwrap();
        }
        if stop_hook {
            writeln!(file, "{}", serde_json::json!({"type":"system","subtype":"stop_hook_summary","uuid":"hook","parentUuid":"answer"})).unwrap();
        }
        let tail = if stop_hook { "hook" } else { "tail" };
        writeln!(file, "{}", serde_json::json!({"type":"system","subtype":"compact_boundary","uuid":"boundary","sessionId":"copied-thread","parentUuid":null,"logicalParentUuid":tail,"compactMetadata":{"preservedSegment":{"headUuid":"answer","tailUuid":tail,"anchorUuid":"summary"}}})).unwrap();
        writeln!(file, "{}", serde_json::json!({"type":"user","uuid":"summary","sessionId":"copied-thread","parentUuid":"boundary","message":{"role":"user","content":"summary sentinel"}})).unwrap();
        let fixture = Fixture::new(dir.path(), Provider::ClaudeCode, &root).await;
        fixture.index().await.unwrap();
        for remove_archive in [false, true] {
            if remove_archive {
                fs::remove_file(&archive).unwrap();
                assert_eq!(fixture.index().await.unwrap().unchanged_sources, 1);
            }
            assert_eq!(fixture.rows().await.len(), 5);
            let rows = context(&fixture, "copied-thread", "tail").await;
            assert_eq!(
                rows.iter()
                    .map(|row| row.content.as_str())
                    .collect::<Vec<_>>(),
                [
                    "root sentinel",
                    "omitted sentinel",
                    "answer sentinel",
                    "tail sentinel"
                ]
            );
        }
        fixture.cleanup().await;
    }
}
