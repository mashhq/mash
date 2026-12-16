//! Memory saves citing a session this machine has not published yet: the save
//! indexes only that session's history, within a bound.
use super::*;
use mash_app::core::{SaveBound as Bound, save_within as mutate_within};
use mash_app::records;
use mash_model::ErrorKind;
use std::{fs, time::Duration};

const QUOTE: &str = "note that staging resets on Mondays";

/// A Claude Code transcript of `session`: `turns` exchanges with long tool
/// output, as a long working session has, then the person's `last` words.
fn transcript(path: &Path, session: &str, turns: usize, last: &str) {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    let mut lines = Vec::new();
    let mut parent = serde_json::Value::Null;
    let mut push = |kind: &str, message: serde_json::Value| {
        let id = format!("{session}-{}", lines.len());
        lines.push(
            serde_json::json!({
                "type": kind, "sessionId": session, "uuid": id, "parentUuid": parent,
                "message": message,
            })
            .to_string(),
        );
        parent = id.into();
    };
    let output = "    let value = compute(input, 42);\n".repeat(400);
    for turn in 0..turns {
        push(
            "user",
            serde_json::json!({"role": "user", "content": format!("turn {turn}: keep going")}),
        );
        let tool = format!("toolu_{turn}");
        push(
            "assistant",
            serde_json::json!({"role": "assistant", "content": [
                {"type": "text", "text": "Reading the file."},
                {"type": "tool_use", "id": tool, "name": "Read", "input": {"file_path": "src/lib.rs"}},
            ]}),
        );
        push(
            "user",
            serde_json::json!({"role": "user", "content": [
                {"type": "tool_result", "tool_use_id": tool, "content": output},
            ]}),
        );
    }
    push(
        "user",
        serde_json::json!({"role": "user", "content": format!("Yes, {last}.")}),
    );
    fs::write(path, lines.join("\n") + "\n").unwrap();
}

/// A note endorsed by the person's words in `session`.
fn save(session: &str) -> records::Mutation {
    save_quoting(session, QUOTE)
}

/// A note endorsed by `quote`, the person's words in `session`.
fn save_quoting(session: &str, quote: &str) -> records::Mutation {
    serde_json::from_value(serde_json::json!({
        "operation_id": format!("save-{session}"),
        "change": {
            "action": "create",
            "scope": {"kind": "personal"},
            "body": {
                "statement": "Staging resets on Mondays",
                "review": "established",
                "details": {"kind": "note", "state": "active"},
                "recorded_by": "test"
            },
            "evidence": [{
                "session_id": session,
                "quote": quote,
                "purpose": "endorsement",
                "expected_fingerprint": null
            }]
        }
    }))
    .unwrap()
}

impl Fixture {
    fn configuration(&self) -> mash_app::config::ResolvedConfig {
        mash_app::config::load(self.paths.config.as_deref()).unwrap()
    }

    async fn chats(&self) -> Vec<String> {
        let history = self.service.store.history();
        let mut chats: Vec<String> = history
            .chats(&self.service.identity)
            .await
            .unwrap()
            .into_iter()
            .map(|chat| chat.id)
            .collect();
        chats.sort();
        chats
    }

    /// A whole pass, once a save's pass still going on has let go of the queue.
    async fn index_after_save(&self) -> mash_protocol::delivery::scan::Summary {
        for _ in 0..600 {
            match self.index().await {
                Err(error) if mash_protocol::delivery::queue_owned(&error) => {
                    tokio::time::sleep(Duration::from_millis(100)).await;
                }
                done => return done.unwrap(),
            }
        }
        panic!("the save's pass never let go of the upload queue")
    }
}

/// A save that cannot publish its session within its bound answers at once
/// with a retryable reason; its pass goes on, reads nothing but the cited
/// session, and leaves the queue as a finished pass does, so the next save
/// succeeds and the next whole pass finds that session unchanged.
#[tokio::test]
#[ignore = "requires disposable PostgreSQL and Qdrant via MASH_TEST_* endpoints"]
async fn native_postgres_a_save_indexes_only_its_session_and_answers_within_its_bound() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("projects");
    transcript(
        &root.join("-home-me-big/big-session.jsonl"),
        "big-session",
        600,
        QUOTE,
    );
    transcript(
        &root.join("-home-me-other/other-session.jsonl"),
        "other-session",
        2,
        "something else",
    );
    let fixture = Fixture::new(dir.path(), Provider::ClaudeCode, &root).await;
    let configuration = fixture.configuration();

    let short = Bound {
        total: Duration::from_millis(50),
        interval: Duration::from_millis(10),
    };
    let error = mutate_within(&configuration, &save("big-session"), short)
        .await
        .unwrap_err();
    assert_eq!(error.error.kind, ErrorKind::IndexBusy);
    assert!(error.error.retryable);
    assert!(
        error.error.message.starts_with(
            "evidence 1: the cited session is not in history yet. This machine is still indexing that session"
        ),
        "{}",
        error.error.message
    );

    // Asked again, the save waits for that pass, as for any other owner.
    let patient = Bound {
        total: Duration::from_secs(120),
        interval: Duration::from_millis(200),
    };
    let receipt = mutate_within(&configuration, &save("big-session"), patient)
        .await
        .unwrap();
    assert_eq!(receipt.revision, 1, "{}", receipt.record_id);
    assert_eq!(fixture.chats().await, ["big-session"]);

    let whole = fixture.index_after_save().await;
    assert_eq!(
        (whole.unchanged_sources, whole.uploaded_sources),
        (1, 1),
        "the save's pass stored its checkpoint and read no other session"
    );
    assert_eq!(fixture.chats().await, ["big-session", "other-session"]);
    fixture.cleanup().await;
}

/// A session found under no name its agent gives is still published: the
/// save falls back to a whole pass, which removes nothing it did not read.
#[tokio::test]
#[ignore = "requires disposable PostgreSQL and Qdrant via MASH_TEST_* endpoints"]
async fn native_postgres_a_save_publishes_a_session_named_otherwise_by_a_whole_pass() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("projects");
    transcript(
        &root.join("-home-me-project/renamed.jsonl"),
        "named-otherwise",
        1,
        QUOTE,
    );
    let fixture = Fixture::new(dir.path(), Provider::ClaudeCode, &root).await;
    let receipt = mutate_within(
        &fixture.configuration(),
        &save("named-otherwise"),
        Bound {
            total: Duration::from_secs(120),
            interval: Duration::from_millis(200),
        },
    )
    .await
    .unwrap();
    assert_eq!(receipt.revision, 1, "{}", receipt.record_id);
    assert_eq!(fixture.chats().await, ["named-otherwise"]);
    assert_eq!(fixture.index().await.unwrap().unchanged_sources, 1);
    fixture.cleanup().await;
}

/// Of a store that keeps several sessions, a save's pass reads only the one
/// it cites, and the history it leaves is unverified, not complete, until a
/// whole pass reads the rest.
#[tokio::test]
#[ignore = "requires disposable PostgreSQL and Qdrant via MASH_TEST_* endpoints"]
async fn native_postgres_a_save_reads_only_its_session_of_a_shared_store() {
    use mash_ingest::certificate::Completeness;
    let dir = tempfile::tempdir().unwrap();
    let store = dir.path().join("opencode.db");
    drop(mash_ingest::test_support::opencode::fixture(&store));
    let fixture = Fixture::new(dir.path(), Provider::Opencode, &store).await;
    let receipt = mutate_within(
        &fixture.configuration(),
        &save_quoting("alpha", "Fix the cBioPortal importer"),
        Bound {
            total: Duration::from_secs(120),
            interval: Duration::from_millis(200),
        },
    )
    .await
    .unwrap();
    assert_eq!(receipt.revision, 1, "{}", receipt.record_id);
    assert_eq!(fixture.chats().await.len(), 1);
    let completeness = || async {
        fixture
            .service
            .store
            .history()
            .head(&fixture.service.identity)
            .await
            .unwrap()
            .unwrap()
            .source_coverage
            .unwrap()
            .completeness
    };
    assert_eq!(completeness().await, Completeness::Unverified);

    let whole = fixture.index_after_save().await;
    assert_eq!((whole.unchanged_sources, whole.uploaded_sources), (1, 1));
    assert_eq!(fixture.chats().await.len(), 2);
    assert_eq!(completeness().await, Completeness::Complete);
    fixture.cleanup().await;
}
