use super::*;

#[tokio::test]
#[ignore = "service-level: requires disposable PostgreSQL and Qdrant (MASH_TEST_*); run via just test-mcp-service"]
async fn scoped_status_reports_canonical_counts_without_proving_absence() {
    let root = tempfile::tempdir().unwrap();
    let (backend, paths) = super::workflows::decision_history(root.path()).await;
    let mash = Mash {
        runtime: None,
        paths: Arc::new(paths),
        gate: Arc::default(),
        model_work: Arc::new(tokio::sync::Semaphore::new(0)),
    };
    for (after, before, messages) in [(0, 2, 4), (2, 3, 0)] {
        let response = mash
            .status(Parameters(
                serde_json::from_value(json!({
                    "coverage":{"provider":["codex"],"after":after,"before":before}
                }))
                .unwrap(),
            ))
            .await;
        assert_ne!(response.is_error, Some(true), "{response:?}");
        let readable = &response.content[0].as_text().unwrap().text;
        assert!(readable.contains("Absence proven: false"));
        assert!(readable.contains("historical-scan-scope-unrecorded"));
        assert!(readable.contains("Provider scan coverage: unknown/unreported"));
        let data = response.structured_content.unwrap();
        assert_eq!(data["coverage"]["absence_proven"], false);
        let member = &data["coverage"]["members"][0];
        assert_eq!(member["retained"]["messages"], messages);
        assert_eq!(member["retained"]["chats"], i64::from(messages > 0));
        assert_eq!(
            member["retained"]["earliest_message_at"],
            if messages > 0 {
                json!(1000)
            } else {
                json!(null)
            }
        );
        assert!(member["providers"].is_null());
    }
    let unknown = mash
        .status(Parameters(
            serde_json::from_value(json!({
                "coverage":{"provider":["claude-code"]}
            }))
            .unwrap(),
        ))
        .await
        .structured_content
        .unwrap();
    assert!(unknown["coverage"]["members"][0]["providers"].is_null());
    assert_eq!(unknown["coverage"]["members"][0]["retained"]["messages"], 0);
    let unavailable = mash
        .status(Parameters(
            serde_json::from_value(json!({
                "coverage":{"node":["missing-machine"]}
            }))
            .unwrap(),
        ))
        .await
        .structured_content
        .unwrap();
    assert_eq!(
        unavailable["coverage"]["unavailable_nodes"],
        json!(["missing-machine"])
    );
    assert_eq!(unavailable["coverage"]["members"], json!([]));
    let invalid = mash
        .status(Parameters(
            serde_json::from_value(json!({
                "coverage":{"after":3,"before":2}
            }))
            .unwrap(),
        ))
        .await;
    assert_eq!(invalid.is_error, Some(true));
    backend.cleanup().await;
}

#[tokio::test]
async fn unavailable_service_cannot_report_scoped_coverage() {
    let root = tempfile::tempdir().unwrap();
    let router = axum::Router::new()
        .route(
            "/v1/freshness",
            axum::routing::get(|| async { axum::http::StatusCode::SERVICE_UNAVAILABLE }),
        )
        .route(
            "/v1/coverage",
            axum::routing::post(|| async { axum::http::StatusCode::SERVICE_UNAVAILABLE }),
        );
    let fixture = super::service::Fixture::start(root.path(), router, "").await;
    let result = fixture
        .mash
        .status(Parameters(
            serde_json::from_value(json!({
                "coverage":{"provider":["codex"]}
            }))
            .unwrap(),
        ))
        .await;
    assert_eq!(result.is_error, Some(true), "{result:?}");
    let value = result.structured_content.unwrap();
    assert!(value.get("coverage").is_none());
    assert!(value["error"]["message"].is_string());
    let status = fixture
        .mash
        .status(Parameters(serde_json::from_value(json!({})).unwrap()))
        .await;
    assert_ne!(status.is_error, Some(true), "{status:?}");
    let value = status.structured_content.unwrap();
    assert_eq!(value["ready"], false);
    assert_eq!(value["server"]["state"], "unavailable");
    assert!(value["history"].is_null());
}
