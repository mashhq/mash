use super::*;
use mash_silver::test_support::{copilot, copilot_chat};
use serde_json::json;
use std::io::Write;

#[tokio::test]
#[ignore = "requires disposable PostgreSQL and Qdrant via MASH_TEST_* endpoints"]
async fn native_postgres_copilot_rejects_partial_refresh_and_reconciles_rewinds() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("events.jsonl");
    copilot::write(&path, &copilot::fixture());
    std::fs::write(dir.path().join("requests.jsonl"), "not a session").unwrap();
    let fixture = Fixture::new(dir.path(), Provider::Copilot, dir.path()).await;
    assert_eq!(fixture.index().await.unwrap().uploaded_sources, 1);
    let rows = fixture.rows().await;
    assert_eq!(rows.len(), 12);
    assert_eq!(
        rows.iter().filter(|row| !row.projection.is_empty()).count(),
        3
    );
    for marker in [
        "privatetoolmarker",
        "privateskillmarker",
        "privateautopilotmarker",
        "subagent",
    ] {
        assert!(rows.iter().all(|row| !row.projection.contains(marker)));
    }
    let prior = fixture.snapshot().await;
    let checkpoints = fixture.checkpoints();
    std::fs::OpenOptions::new()
        .append(true)
        .open(&path)
        .unwrap()
        .write_all(b"{\"type\":")
        .unwrap();
    let rejected = fixture.index().await.unwrap();
    assert_eq!(
        (rejected.rejected_sources, rejected.malformed_records),
        (1, 1)
    );
    fixture.assert_retained(&prior, &checkpoints).await;
    let mut valid = copilot::fixture();
    valid.push(copilot::record(
        "new",
        "assistant.message",
        json!({"messageId":"new","content":"Structural variant validation is complete."}),
    ));
    copilot::write(&path, &valid);
    assert_eq!(fixture.index().await.unwrap().uploaded_sources, 1);
    assert_eq!(fixture.rows().await.len(), 13);
    copilot::write(&path, &valid[..4]);
    fixture.index().await.unwrap();
    assert_eq!(fixture.rows().await.len(), 4);
    assert!(
        fixture
            .rows()
            .await
            .iter()
            .all(|row| !row.projection.contains("Structural"))
    );
    assert_eq!(fixture.index().await.unwrap().unchanged_sources, 1);
    fixture.cleanup().await;
}

#[tokio::test]
#[ignore = "requires disposable PostgreSQL and Qdrant via MASH_TEST_* endpoints"]
async fn native_postgres_copilot_chat_retries_torn_logs_and_removes_catalog_sources() {
    let native = copilot_chat::Fixture::new(false);
    native.write("json", &copilot_chat::session().to_string());
    let fixture = Fixture::new(native.dir.path(), Provider::Copilot, &native.db).await;
    fixture.index().await.unwrap();
    let prior = fixture.snapshot().await;
    let checkpoints = fixture.checkpoints();
    let rows = fixture.rows().await;
    assert_eq!(
        rows.iter().filter(|row| !row.projection.is_empty()).count(),
        2
    );
    for marker in [
        "privatetoolmarker",
        "privatefirstthought",
        "privatefuturemarker",
    ] {
        assert!(rows.iter().all(|row| !row.projection.contains(marker)));
    }
    let refreshed = copilot_chat::log(&[
        json!({"kind":0,"v":copilot_chat::session()}),
        json!({"kind":1,"k":["requests",0,"message","text"],"v":"structural variants"}),
    ]);
    native.write("jsonl", &format!("{refreshed}{{\"kind\":"));
    let rejected = fixture.index().await.unwrap();
    assert_eq!(
        (rejected.rejected_sources, rejected.malformed_records),
        (1, 1)
    );
    fixture.assert_retained(&prior, &checkpoints).await;
    native.write("jsonl", &refreshed);
    fixture.index().await.unwrap();
    let rows = fixture.rows().await;
    assert_eq!(rows.len(), 6);
    assert!(
        rows.iter()
            .any(|row| row.projection == "structural variants")
    );
    assert!(rows.iter().all(|row| !row.projection.contains("importer")));
    assert!(
        rows.iter()
            .any(|row| row.projection == "Validate mutation metadata before importing.")
    );
    native.catalog(&json!({}));
    fixture.index().await.unwrap();
    assert!(fixture.rows().await.is_empty());
    fixture.cleanup().await;
}
