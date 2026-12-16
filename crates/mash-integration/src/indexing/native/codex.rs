use super::*;
use mash_silver::test_support::codex_store;
use serde_json::json;

fn message(id: &str, text: &str) -> String {
    json!({"type":"agentMessage","id":id,"text":text}).to_string()
}

#[tokio::test]
#[ignore = "requires disposable PostgreSQL and Qdrant via MASH_TEST_* endpoints"]
async fn native_postgres_codex_checkpoints_track_thread_rows_metadata_and_explicit_rereads() {
    let dir = tempfile::tempdir().unwrap();
    let (path, history, state) = codex_store::fixture(dir.path());
    history.execute_batch("ALTER TABLE thread_items ADD COLUMN updated_at_ordinal INTEGER NOT NULL DEFAULT 0; UPDATE thread_items SET updated_at_ordinal=rollout_ordinal;").unwrap();
    state
        .execute(
            "INSERT INTO threads VALUES('beta','Second','/repo',NULL,1,2,1000,2000,?1,'paginated')",
            [dir.path().join("beta.jsonl").to_str().unwrap()],
        )
        .unwrap();
    history
        .execute(
            "INSERT INTO thread_items VALUES('beta','turn','b1',0,2000,?1,0)",
            [message("b1", "betagarnet")],
        )
        .unwrap();
    let fixture = Fixture::new(dir.path(), Provider::Codex, &path).await;
    assert_eq!(fixture.index().await.unwrap().uploaded_sources, 2);
    assert_eq!(fixture.index().await.unwrap().unchanged_sources, 2);
    history
        .execute(
            "INSERT INTO thread_items VALUES('beta','turn','b2',1,2000,?1,1)",
            [message("b2", "betaopal")],
        )
        .unwrap();
    assert_eq!(fixture.index().await.unwrap().unchanged_sources, 1);
    assert!(
        fixture
            .rows()
            .await
            .iter()
            .any(|row| row.projection == "betaopal")
    );
    assert_eq!(fixture.index().await.unwrap().unchanged_sources, 2);
    history
        .execute(
            "UPDATE thread_items SET item_json=?1,updated_at_ordinal=9 WHERE item_id='a'",
            [message("a", "visiblejaspr")],
        )
        .unwrap();
    assert_eq!(fixture.index().await.unwrap().unchanged_sources, 1);
    let rows = fixture.rows().await;
    assert!(rows.iter().any(|row| row.projection == "visiblejaspr"));
    assert!(rows.iter().all(|row| row.projection != "visibleamber"));
    let full = fixture
        .index_with(IndexRequest {
            full: true,
            ..Default::default()
        })
        .await
        .unwrap();
    assert_eq!((full.uploaded_sources, full.unchanged_sources), (2, 0));
    assert_eq!(fixture.index().await.unwrap().unchanged_sources, 2);
    state
        .execute("UPDATE threads SET title='Renamed' WHERE id='beta'", [])
        .unwrap();
    assert_eq!(fixture.index().await.unwrap().unchanged_sources, 1);
    assert_eq!(fixture.index().await.unwrap().unchanged_sources, 2);
    let prior = fixture.snapshot().await;
    let checkpoints = fixture.checkpoints();
    history
        .execute(
            "UPDATE thread_items SET item_json='{}',updated_at_ordinal=10 WHERE item_id='u'",
            [],
        )
        .unwrap();
    assert!(fixture.index().await.is_err());
    fixture.assert_retained(&prior, &checkpoints).await;
    history.execute("UPDATE thread_items SET item_json=?1,updated_at_ordinal=11 WHERE item_id='u'", [json!({"type":"userMessage","id":"u","content":[{"type":"text","text":"visiblequartz"}]}).to_string()]).unwrap();
    fixture.index().await.unwrap();
    assert_eq!(fixture.snapshot().await, prior);
    fixture.cleanup().await;
}

#[tokio::test]
#[ignore = "requires disposable PostgreSQL and Qdrant via MASH_TEST_* endpoints"]
async fn native_postgres_codex_old_store_rereads_all_threads_and_replaces_jsonl_mirror() {
    let dir = tempfile::tempdir().unwrap();
    let (_path, history, state) = codex_store::fixture(dir.path());
    let mirror = dir.path().join("rollout.jsonl");
    std::fs::write(&mirror, concat!(
        "{\"type\":\"session_meta\",\"payload\":{\"id\":\"alpha\",\"cwd\":\"/repo\"}}\n",
        "{\"type\":\"response_item\",\"payload\":{\"type\":\"message\",\"role\":\"user\",\"content\":[{\"type\":\"input_text\",\"text\":\"legacyzircon\"}]}}\n"
    )).unwrap();
    let fixture = Fixture::new(dir.path(), Provider::Codex, &mirror).await;
    fixture.index().await.unwrap();
    assert!(
        fixture
            .rows()
            .await
            .iter()
            .any(|row| row.projection == "legacyzircon")
    );
    let config = fixture.paths.config.as_ref().unwrap();
    let content = std::fs::read_to_string(config)
        .unwrap()
        .replace(mirror.to_str().unwrap(), dir.path().to_str().unwrap());
    std::fs::write(config, content).unwrap();
    fixture.index().await.unwrap();
    let rows = fixture.rows().await;
    assert_eq!(rows.len(), 4);
    assert!(rows.iter().any(|row| row.projection == "visiblequartz"));
    assert!(rows.iter().all(|row| row.projection != "legacyzircon"));
    state
        .execute(
            "INSERT INTO threads VALUES('beta','Second','/repo',NULL,1,2,1000,2000,?1,'paginated')",
            [dir.path().join("beta.jsonl").to_str().unwrap()],
        )
        .unwrap();
    history
        .execute(
            "INSERT INTO thread_items VALUES('beta','turn','b1',0,2000,?1)",
            [message("b1", "betagarnet")],
        )
        .unwrap();
    assert_eq!(fixture.index().await.unwrap().uploaded_sources, 2);
    assert_eq!(fixture.index().await.unwrap().unchanged_sources, 2);
    history
        .execute(
            "UPDATE thread_items SET created_at_ms=2001 WHERE item_id='b1'",
            [],
        )
        .unwrap();
    assert_eq!(fixture.index().await.unwrap().uploaded_sources, 2);
    fixture.cleanup().await;
}
