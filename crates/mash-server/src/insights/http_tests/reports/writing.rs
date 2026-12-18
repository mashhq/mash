//! A service-owned report attempt runs once through the real checked gateway.
use super::*;
use mash_protocol::{
    insights::{
        document_sections::WritingStatus,
        documents::{MonthPreset, PreparedDocument},
        report_writing::{Action, SectionTarget},
    },
    shared::server::configuration::Assistant,
};
use std::sync::atomic::{AtomicUsize, Ordering};

#[tokio::test]
#[ignore = "requires disposable PostgreSQL and Qdrant endpoints"]
async fn service_writes_a_scoped_section_once_and_an_existing_month_stays_idle() {
    let data = tempfile::tempdir().unwrap();
    let reports = tempfile::tempdir().unwrap();
    let fixture = crate::test_support::Service::start(data.path()).await;
    fixture.seed(&super::sections::chat()).await;
    let calls = Arc::new(AtomicUsize::new(0));
    let (api, model) = model(calls.clone()).await;
    let configuration: Assistant = toml::from_str(&format!(
        "base_url={api:?}\ntoken_env='MASH_TEST_ASSISTANT_KEY'\nmodel='fixture/writer'\n[groups.{:?}]\n",
        fixture.identity.group_id,
    )).unwrap();
    let mut application = app();
    application.assistant =
        crate::assistant::Gateway::with_token(configuration, "fixture-model-key");
    application.store = fixture.store.clone();
    application.insights_reports = Some(Arc::new(reports.path().to_path_buf()));
    application.nodes = crate::roster::Nodes::fixed(std::collections::HashMap::from([(
        blake3::hash(b"fixture-token"),
        fixture.identity.clone(),
    )]));
    let server = serve(application, Probe::default()).await;
    let preset = MonthPreset {
        month: "1970-01-01".into(),
        time_zone: "UTC".into(),
    };
    let document = post(
        &server,
        "fixture-token",
        mash_model::service_protocol::PROTOCOL,
        json!({
            "operation": "document", "request": {"action": "month", "preset": preset}
        }),
    )
    .await;
    let prepared: PreparedDocument =
        serde_json::from_value(document["result"]["prepared"].clone()).unwrap();
    let target = SectionTarget {
        id: prepared.report.id,
        expected_revision: prepared.report.revision,
        expected_scope_key: prepared.scope_key,
        section_id: "summary".into(),
        preset: Some(preset.clone()),
    };
    let attempt = "1234567890abcdef".repeat(2);
    let start = Action::StartSection {
        target: target.clone(),
        consent: true,
        attempt: attempt.clone(),
        require_decisions: false,
    };
    assert!(matches!(
        request(&server, &start).await,
        WritingStatus::Writing { .. }
    ));
    let final_status = tokio::time::timeout(Duration::from_secs(180), async {
        loop {
            let status = request(
                &server,
                &Action::SectionStatus {
                    target: target.clone(),
                },
            )
            .await;
            if !matches!(status, WritingStatus::Writing { .. }) {
                break status;
            }
            tokio::time::sleep(Duration::from_millis(500)).await;
        }
    })
    .await
    .unwrap();
    assert!(
        matches!(&final_status, WritingStatus::Complete { attempt: id, .. } if id == &attempt),
        "{final_status:?}"
    );
    assert_eq!(request(&server, &start).await, final_status);
    assert_eq!(
        request(
            &server,
            &Action::StartMonth {
                preset,
                require_decisions: false
            }
        )
        .await,
        WritingStatus::Idle
    );
    assert_eq!(calls.load(Ordering::SeqCst), 1);
    model.abort();
    fixture.cleanup().await;
}

async fn request(server: &Served, action: &Action) -> WritingStatus {
    let url = server
        .url
        .replace("/analytics/runtime", "/analytics/report-writing");
    let response = client()
        .post(url)
        .bearer_auth("fixture-token")
        .timeout(Duration::from_secs(185))
        .json(action)
        .send()
        .await
        .unwrap();
    let status = response.status();
    let body = response.text().await.unwrap();
    assert_eq!(status, StatusCode::OK, "{body}");
    serde_json::from_str(&body).unwrap()
}

async fn model(calls: Arc<AtomicUsize>) -> (String, tokio::task::JoinHandle<()>) {
    use axum::{Json, Router, extract::State, http::HeaderMap, routing::post};
    async fn completion(
        State(calls): State<Arc<AtomicUsize>>,
        headers: HeaderMap,
        Json(body): Json<Value>,
    ) -> Json<Value> {
        calls.fetch_add(1, Ordering::SeqCst);
        assert_eq!(headers["authorization"], "Bearer fixture-model-key");
        assert_eq!(body["model"], "fixture/writer");
        assert!(
            body["messages"]
                .to_string()
                .contains("Explain the indexing stall.")
        );
        Json(json!({
            "id": "test", "model": "fixture/writer", "object": "chat.completion", "created": 1,
            "choices": [{"index": 0, "finish_reason": "stop", "message": {
                "role": "assistant", "content": "{\"kind\":\"summary\",\"headline\":\"A measured day\",\"summary\":\"We investigated an indexing stall.\"}"
            }}],
            "usage": {"prompt_tokens": 400, "completion_tokens": 30, "total_tokens": 430, "cost": 0.0001}
        }))
    }
    let router = Router::new()
        .route("/v1/chat/completions", post(completion))
        .with_state(calls);
    let socket = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = socket.local_addr().unwrap();
    let task = tokio::spawn(async move { axum::serve(socket, router).await.unwrap() });
    (format!("http://{address}/v1"), task)
}
