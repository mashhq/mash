//! Native document requests check configuration and machine authority before I/O.
use super::*;

fn read() -> Value {
    json!({"operation":"document_read","definition":{"name":"Review","time_zone":"UTC"},
        "period":{"start":"1970-01-01T00:00:00Z","end":"1970-01-02T00:00:00Z","time_zone":"UTC"},
        "dataset":{"sources":[],"source_revision":"fixture"}})
}

#[tokio::test]
async fn native_document_read_needs_configured_storage_without_requiring_python() {
    let server = serve(app(None), Probe::default()).await;
    for protocol in protocols() {
        let response = post(&server, "fixture-token", protocol, read()).await;
        assert_eq!(
            response["error"]["code"], "reports_unavailable",
            "{response}"
        );
    }
    let unauthenticated = client()
        .post(&server.url)
        .json(&read())
        .send()
        .await
        .unwrap();
    assert_eq!(unauthenticated.status(), StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn native_document_read_refuses_other_machine_before_creating_group_storage() {
    let root = tempfile::tempdir().unwrap();
    let mut application = app(None);
    application.insights_reports = Some(Arc::new(root.path().to_path_buf()));
    let server = serve(application, Probe::default()).await;
    for protocol in protocols() {
        let mut body = read();
        body["definition"]["scope"] = json!({"nodes":["another-groups-machine"]});
        let response = post(&server, "fixture-token", protocol, body).await;
        assert_eq!(response["error"]["code"], "unknown_selection", "{response}");
        assert!(std::fs::read_dir(root.path()).unwrap().next().is_none());
    }
}
