use crate::{Dash, core};
use serde_json::{Value, json};
use std::sync::{
    Arc,
    atomic::{AtomicUsize, Ordering},
};

struct Fixture {
    state: Arc<Dash>,
    _directory: tempfile::TempDir,
    task: tokio::task::JoinHandle<()>,
    calls: Arc<AtomicUsize>,
}

impl Drop for Fixture {
    fn drop(&mut self) {
        self.task.abort();
    }
}

async fn fixture(enabled: bool) -> Fixture {
    let directory = tempfile::tempdir().unwrap();
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let calls = Arc::new(AtomicUsize::new(0));
    let count = calls.clone();
    let service = axum::Router::new().route(
        "/v1/analytics/interpret",
        axum::routing::post(move |headers: axum::http::HeaderMap, axum::Json(body): axum::Json<Value>| {
            assert_eq!(headers["authorization"], crate::tests::service::credential());
            assert_eq!(body["question"], "What did I repeat?");
            assert_eq!(body["consent"], true);
            assert!(body.get("messages").is_none());
            count.fetch_add(1, Ordering::SeqCst);
            async {
                axum::Json(json!({
                    "kind":"repeated_instructions", "model":"fixture/model", "source_revision":"r1",
                    "sources":[], "analyzed_messages":2, "matched_messages":2, "truncated":false,
                    "sql":null, "groups":[{"title":"Names", "summary":"Names were requested.",
                    "evidence":[{"source_id":"laptop","chat_id":"chat","message_id":"one","quote":"names"},
                                {"source_id":"laptop","chat_id":"chat","message_id":"two","quote":"names"}],
                    "measurements":[]}]
                }))
            }
        }),
    );
    let task = tokio::spawn(async move {
        axum::serve(listener, service).await.unwrap();
    });
    let config = directory.path().join("config.toml");
    std::fs::write(
        &config,
        format!(
            "version = 1\n[providers]\n[server]\ngroup_id='fixture'\nnode_id='home'\napi_url='http://{address}'\ntoken_env='HOME'\n[assistant]\nbase_url = 'https://models.example.com/v1'\n\
             token_env = 'MASH_TEST_API_TOKEN'\nmodel = 'fixture/model'\nenabled = {enabled}\n"
        ),
    )
    .unwrap();
    let paths = core::Paths {
        config: Some(config),
        models_dir: None,
    };
    let state = Dash {
        console: std::sync::Arc::new(crate::console::StubConsole::new()),
        paths,
        hosts: crate::allowed_hosts(address),
        loopback: true,
        access: crate::access::Access::new(None),
        model_work: Arc::new(tokio::sync::Semaphore::new(0)),
        services: crate::services::Services::load(None).unwrap(),
        live: crate::live::Live::new(None),
        questions: Arc::new(tokio::sync::Semaphore::new(2)),
    };
    Fixture {
        state: Arc::new(state),
        _directory: directory,
        task,
        calls,
    }
}

#[tokio::test]
async fn interpretation_router_checks_origin_and_relays_only_the_request() {
    let mut fixture = fixture(true).await;
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let token = "0123456789abcdef0123456789abcdef";
    let state = Arc::get_mut(&mut fixture.state).unwrap();
    state.hosts = crate::allowed_hosts(address);
    state.loopback = false;
    state.access = crate::access::Access::new(Some(token));
    let router = crate::router(fixture.state.clone());
    let task = tokio::spawn(async move {
        axum::serve(listener, router).await.unwrap();
    });
    let client = reqwest::Client::new();
    let url = format!("http://{address}/api/insights/interpret");
    let body = json!({
        "kind":"repeated_instructions","question":"What did I repeat?","consent":true
    });
    let stranger = client.post(&url).json(&body).send().await.unwrap();
    assert_eq!(stranger.status(), reqwest::StatusCode::UNAUTHORIZED);
    let foreign = client
        .post(&url)
        .bearer_auth(token)
        .header("Origin", "https://attacker.invalid")
        .json(&body)
        .send()
        .await
        .unwrap();
    assert_eq!(foreign.status(), reqwest::StatusCode::FORBIDDEN);
    assert_eq!(fixture.calls.load(Ordering::SeqCst), 0);
    let response = client
        .post(&url)
        .bearer_auth(token)
        .header("Origin", format!("http://{address}"))
        .json(&body)
        .send()
        .await
        .unwrap();
    let status = response.status();
    let result: Value = response.json().await.unwrap();
    assert_eq!(status, reqwest::StatusCode::OK, "{result}");
    assert_eq!(result["analyzed_messages"], 2);
    assert_eq!(result["groups"][0]["evidence"].as_array().unwrap().len(), 2);
    assert_eq!(fixture.calls.load(Ordering::SeqCst), 1);
    task.abort();
}

#[tokio::test]
async fn dashboard_checks_consent_and_the_local_mashy_switch_before_relaying() {
    let request = |consent| mash_app::core::insights::interpret::Request {
        kind: mash_app::core::insights::interpret::Kind::RepeatedInstructions,
        question: "What did I repeat?".into(),
        filters: mash_app::core::insights::interpret::Filters::default(),
        consent,
    };
    let active = fixture(true).await;
    assert!(super::run(&active.state, request(false)).await.is_err());
    assert_eq!(active.calls.load(Ordering::SeqCst), 0);
    let disabled = fixture(false).await;
    assert!(super::run(&disabled.state, request(true)).await.is_err());
    assert_eq!(disabled.calls.load(Ordering::SeqCst), 0);
}
