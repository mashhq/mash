use super::{ReadRequest, documents, prepare, read};
use crate::insights::reflection::section::tests::{Mode, fixture, page};

#[tokio::test]
async fn monthly_report_read_reaches_runtime_through_the_authenticated_http_router() {
    let mut fixture = fixture(Mode::Writes).await;
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let token = "0123456789abcdef0123456789abcdef";
    let state = std::sync::Arc::get_mut(&mut fixture.dash).unwrap();
    state.hosts = crate::allowed_hosts(address);
    state.loopback = false;
    state.access = crate::access::Access::new(Some(token));
    assert!(!state.services.managed());
    let router = crate::router(fixture.dash.clone());
    let task = tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });
    let response = reqwest::Client::new()
        .post(format!("http://{address}/api/insights/documents/month"))
        .bearer_auth(token)
        .header("Origin", format!("http://{address}"))
        .json(&serde_json::json!({"month":"2026-11-01","time_zone":"America/New_York"}))
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), reqwest::StatusCode::OK);
    let result: serde_json::Value = response.json().await.unwrap();
    assert_eq!(result["prepared"]["scope_key"], "scope");
    assert_eq!(result["prepared"]["preset"]["month"], "2026-11-01");
    assert_eq!(
        result["data"]["context"]["source_revision"],
        page().data.context.source_revision
    );
    assert!(
        !fixture
            .server
            .requests
            .lock()
            .unwrap()
            .iter()
            .any(|(path, _)| path == "/chat/completions")
    );
    task.abort();
}

#[tokio::test]
async fn monthly_preset_uses_common_read_without_writes_and_binds_followup_identity() {
    let fixture = fixture(Mode::Writes).await;
    let expected = page().prepared;
    let request = || ReadRequest {
        id: expected.report.id.clone(),
        expected_revision: expected.report.revision,
        preset: Some(documents::MonthPreset {
            month: "2026-11-01".into(),
            time_zone: "America/New_York".into(),
        }),
    };
    let result = read(&fixture.dash, request()).await.unwrap();
    assert_eq!(result.prepared.report.id, expected.report.id);
    assert_eq!(result.prepared.preset.unwrap().month, "2026-11-01");
    let mut wrong_id = request();
    wrong_id.id = "another-report".into();
    assert!(prepare(&fixture.dash, wrong_id).await.is_err());
    let mut wrong_revision = request();
    wrong_revision.expected_revision += 1;
    assert!(prepare(&fixture.dash, wrong_revision).await.is_err());
    let requests = fixture.server.requests.lock().unwrap();
    let definitions: Vec<_> = requests
        .iter()
        .filter(|(_, body)| body["operation"] == "document")
        .collect();
    assert_eq!(definitions.len(), 3);
    for (_, body) in definitions {
        assert_eq!(body["request"]["action"], "month");
        assert_eq!(body["request"]["preset"]["month"], "2026-11-01");
        assert_eq!(body["request"]["preset"]["time_zone"], "America/New_York");
    }
    assert_eq!(
        requests
            .iter()
            .filter(|(_, body)| body["operation"] == "document_read")
            .count(),
        1
    );
    assert!(!requests.iter().any(|(path, _)| path == "/chat/completions"));
}
