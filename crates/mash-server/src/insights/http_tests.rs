use super::*;
#[cfg(feature = "test-support")]
mod categories;
#[cfg(feature = "test-support")]
#[path = "http_tests/prepare.rs"]
mod prepare;
mod reflection;
mod reports;
mod topics;
use axum::{body::Body, middleware::Next};
use futures_util::StreamExt;
use std::sync::{
    Arc,
    atomic::{AtomicUsize, Ordering},
};

fn client() -> reqwest::Client {
    let mut headers = reqwest::header::HeaderMap::new();
    crate::shared::client::window::insert(&mut headers);
    reqwest::Client::builder()
        .default_headers(headers)
        .timeout(Duration::from_secs(5))
        .build()
        .unwrap()
}

#[derive(Clone, Default)]
struct Probe {
    polls: Arc<AtomicUsize>,
    entered: Arc<tokio::sync::Notify>,
}

async fn probe(State(probe): State<Probe>, request: Request, next: Next) -> Response {
    let (parts, body) = request.into_parts();
    let polls = probe.polls.clone();
    let body = Body::from_stream(body.into_data_stream().inspect(move |_| {
        polls.fetch_add(1, Ordering::SeqCst);
    }));
    probe.entered.notify_one();
    next.run(Request::from_parts(parts, body)).await
}

pub(in crate::insights) fn app() -> App {
    let identity = Identity {
        group_id: "chart-fixture".into(),
        node_id: "machine".into(),
        generation: "fixture".into(),
        dimensions: 384,
    };
    App {
        topic_changes: Arc::default(),
        insights_reports: None,
        prepare_pause: None,
        deployment: crate::deployment::Gate::default(),
        activity: crate::shared::activity::Registry::default(),
        mutation_capacity: 2,
        store: mash_history::store::Store::unavailable(),
        nodes: crate::roster::Nodes::fixed(std::collections::HashMap::from([(
            blake3::hash(b"fixture-token"),
            identity,
        )])),
        live: None,
        joins: capacity(),
        connections: crate::connection::Inbox::default(),
        uploads: capacity(),
        waiters: capacity(),
        presence: crate::presence::Presence::default(),
        insights_capacity: capacity(),
        usage: crate::usage::Recorder::default(),
        annotations: crate::annotations::Annotations::default(),
        assistant: crate::assistant::Gateway::default(),
    }
}

struct Served {
    url: String,
    task: tokio::task::JoinHandle<()>,
}

impl Drop for Served {
    fn drop(&mut self) {
        self.task.abort();
    }
}

async fn serve(app: App, probe: Probe) -> Served {
    let router = crate::router(app).layer(axum::middleware::from_fn_with_state(probe, self::probe));
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!(
        "http://{}/v1/analytics/runtime",
        listener.local_addr().unwrap()
    );
    let task = tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });
    Served { url, task }
}

#[tokio::test]
async fn insights_chart_without_python_serves_current_and_previous_clients() {
    let server = serve(app(), Probe::default()).await;
    for protocol in [
        mash_model::service_protocol::PROTOCOL,
        mash_model::service_protocol::OLDEST_CLIENT,
    ] {
        let response = client()
            .post(&server.url)
            .bearer_auth("fixture-token")
            .header(
                mash_model::service_protocol::PROTOCOL_HEADER,
                protocol.to_string(),
            )
            .json(&super::chart::tests::request())
            .send()
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::OK);
        let response: serde_json::Value = response.json().await.unwrap();
        assert_eq!(response["ok"], true);
        assert_eq!(
            response["result"]["rows"][0][1],
            "1.000000000000000000000000001"
        );
    }
}

#[tokio::test]
async fn insights_chart_auth_and_capacity_precede_body_polling() {
    let app = app();
    let probe = Probe::default();
    let server = serve(app.clone(), probe.clone()).await;
    let client = client();
    let response = client
        .post(&server.url)
        .bearer_auth("wrong-token")
        .body("not read")
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::UNAUTHORIZED);
    assert_eq!(probe.polls.load(Ordering::SeqCst), 0);
    let first = app.insights_capacity.clone().acquire_owned().await.unwrap();
    let second = app.insights_capacity.clone().acquire_owned().await.unwrap();
    // Discard the notification from the refused request.
    probe.entered.notified().await;
    let url = server.url.clone();
    let task = tokio::spawn(async move {
        client
            .post(url)
            .bearer_auth("fixture-token")
            .json(&super::chart::tests::request())
            .send()
            .await
            .unwrap()
    });
    tokio::time::timeout(Duration::from_secs(2), probe.entered.notified())
        .await
        .unwrap();
    assert_eq!(probe.polls.load(Ordering::SeqCst), 0);
    drop(first);
    let response = tokio::time::timeout(Duration::from_secs(2), task)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    assert!(probe.polls.load(Ordering::SeqCst) > 0);
    drop(second);
}

#[tokio::test]
async fn insights_malformed_chart_is_truthful_without_a_runtime() {
    let server = serve(app(), Probe::default()).await;
    for input in ["{", r#"{"operation":"chart","chart":{}}"#] {
        let response = client()
            .post(&server.url)
            .bearer_auth("fixture-token")
            .body(input)
            .send()
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::OK);
        let response: serde_json::Value = response.json().await.unwrap();
        assert_eq!(response["error"]["code"], "invalid_request");
    }
    let response = client()
        .post(&server.url)
        .bearer_auth("fixture-token")
        .json(&serde_json::json!({"operation":"analysis"}))
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    let body: serde_json::Value = response.json().await.unwrap();
    assert_eq!(body["error"]["code"], "invalid_request");
}
