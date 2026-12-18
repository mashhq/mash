use super::{Dash, MAX_QUESTIONS};
use axum::{
    Json, Router,
    http::HeaderMap,
    routing::{get, post},
};
use serde_json::{Value, json};
use std::sync::{
    Arc,
    atomic::{AtomicUsize, Ordering},
};

const TOKEN: &str = "0123456789abcdef0123456789abcdef";

struct Fixture {
    directory: tempfile::TempDir,
    address: std::net::SocketAddr,
    asks: Arc<AtomicUsize>,
    task: tokio::task::JoinHandle<()>,
}

impl Drop for Fixture {
    fn drop(&mut self) {
        self.task.abort();
    }
}

impl Fixture {
    fn url(&self) -> String {
        format!("http://{}/api/assistant", self.address)
    }
}

async fn fixture(enabled: bool, access: Option<&str>) -> Fixture {
    let directory = tempfile::tempdir().unwrap();
    let asks = Arc::new(AtomicUsize::new(0));
    let counted = asks.clone();
    let history = if enabled {
        crate::tests::service::gateway(
            crate::tests::service::offered("test/model", None, 24_000, Some("low")),
            Router::new().route("/models", get(|| async {
                Json(json!({"data":[{"id":"test/model"},{"id":"another/model"},{"id":"test/model"}]}))
            })),
        )
        .route("/v1/assistant/ask", post(move |headers: HeaderMap, Json(body): Json<Value>| {
            let counted = counted.clone();
            async move {
                assert_eq!(headers["authorization"], crate::tests::service::credential());
                assert_eq!(headers["x-mash-node"], "local");
                assert_eq!(headers["x-mash-group"], "fixture");
                assert_eq!(body["ask"]["messages"][0]["content"], "hi");
                assert!(body["local"]["agents"].is_array());
                counted.fetch_add(1, Ordering::SeqCst);
                (
                    [("content-type", "text/event-stream")],
                    concat!(
                        ": live\n\n",
                        "data: {\"type\":\"searching\"}\n\n",
                        "data: {\"type\":\"text\",\"delta\":\"Hello.\"}\n\n",
                        "data: {\"type\":\"done\",\"partial\":false}\n\n",
                    ),
                )
            }
        }))
    } else {
        Router::new().route(
            "/v1/assistant/ask",
            post(|| async { reqwest::StatusCode::CONFLICT }),
        )
    };
    let paths = crate::tests::service::serve(directory.path(), history).await;
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let app = super::super::router(Arc::new(Dash {
        console: crate::mcp::console::Console::new(paths.clone()),
        paths,
        hosts: super::super::allowed_hosts(address),
        loopback: access.is_none(),
        access: super::super::access::Access::new(access),
        model_work: Arc::new(tokio::sync::Semaphore::new(0)),
        services: super::super::services::Services::load(None).unwrap(),
        live: super::super::live::Live::new(None),
        questions: Arc::new(tokio::sync::Semaphore::new(MAX_QUESTIONS)),
        reflections: crate::insights::Writings::default(),
    }));
    let task = tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    Fixture {
        directory,
        address,
        asks,
        task,
    }
}

fn question() -> Value {
    json!({"messages":[{"role":"user","content":"hi"}], "utc_offset":120})
}

#[tokio::test]
async fn dashboard_relays_the_services_events_once() {
    let fixture = fixture(true, None).await;
    let response = reqwest::Client::new()
        .post(fixture.url())
        .json(&question())
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), reqwest::StatusCode::OK);
    assert_eq!(response.headers()["content-type"], "text/event-stream");
    let body = response.text().await.unwrap();
    assert!(body.starts_with(": live\n\n"));
    let events: Vec<Value> = body
        .lines()
        .filter_map(|line| line.strip_prefix("data:"))
        .map(|value| serde_json::from_str(value).unwrap())
        .collect();
    assert_eq!(
        events,
        vec![
            json!({"type":"searching"}),
            json!({"type":"text","delta":"Hello."}),
            json!({"type":"done","partial":false}),
        ]
    );
    assert_eq!(fixture.asks.load(Ordering::SeqCst), 1);
}

#[tokio::test]
async fn a_machine_can_disable_its_dashboard_assistant() {
    let fixture = fixture(true, None).await;
    let path = fixture.directory.path().join("config.toml");
    let mut existing = std::fs::read_to_string(&path).unwrap();
    existing.push_str("\n[assistant]\nbase_url='https://models.example.com/v1'\ntoken_env='MASH_UNUSED_TEST_KEY'\nmodel='test/model'\nenabled=false\n");
    std::fs::write(path, existing).unwrap();
    let refused = reqwest::Client::new()
        .post(fixture.url())
        .json(&question())
        .send()
        .await
        .unwrap();
    assert_eq!(refused.status(), reqwest::StatusCode::CONFLICT);
    assert_eq!(fixture.asks.load(Ordering::SeqCst), 0);
}

#[tokio::test]
async fn dashboard_asks_require_sign_in_origin_and_a_user_turn() {
    let fixture = fixture(true, Some(TOKEN)).await;
    let client = reqwest::Client::new();
    let stranger = client
        .post(fixture.url())
        .json(&question())
        .send()
        .await
        .unwrap();
    assert_eq!(stranger.status(), reqwest::StatusCode::UNAUTHORIZED);
    let elsewhere = client
        .post(fixture.url())
        .bearer_auth(TOKEN)
        .header("Origin", "https://attacker.invalid")
        .json(&question())
        .send()
        .await
        .unwrap();
    assert_eq!(elsewhere.status(), reqwest::StatusCode::FORBIDDEN);
    for body in [
        json!({"messages":[]}),
        json!({"messages":[{"role":"assistant","content":"hi"}]}),
        json!({"messages":[{"role":"system","content":"hi"}]}),
        json!({"messages":[{"role":"user","content":"hi"}], "local":{}}),
    ] {
        let invalid = client
            .post(fixture.url())
            .bearer_auth(TOKEN)
            .json(&body)
            .send()
            .await
            .unwrap();
        assert_eq!(invalid.status(), reqwest::StatusCode::BAD_REQUEST, "{body}");
    }
    assert_eq!(fixture.asks.load(Ordering::SeqCst), 0);
}

#[tokio::test]
async fn dashboard_keeps_model_status_and_availability() {
    let enabled = fixture(true, None).await;
    let status: Value = reqwest::get(enabled.url())
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(status, json!({"enabled":true,"model":"test/model"}));
    let models: Value = reqwest::get(format!("{}/models", enabled.url()))
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(models, json!({"models":["another/model","test/model"]}));

    let disabled = fixture(false, None).await;
    let status: Value = reqwest::get(disabled.url())
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(status, json!({"enabled":false,"model":null}));
    let refused = reqwest::Client::new()
        .post(disabled.url())
        .json(&question())
        .send()
        .await
        .unwrap();
    assert_eq!(refused.status(), reqwest::StatusCode::CONFLICT);
}
