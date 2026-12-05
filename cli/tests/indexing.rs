use super::service::Fixture;
use super::*;
use mash_model::provider::Provider;

mod incomplete;

fn source(fixture: &Fixture) -> std::path::PathBuf {
    let root = fixture.path().join("provider");
    std::fs::create_dir(&root).unwrap();
    std::fs::write(root.join("session.jsonl"), concat!(
        "{\"type\":\"session_meta\",\"payload\":{\"id\":\"thread\"}}\n",
        "{\"type\":\"response_item\",\"payload\":{\"type\":\"message\",\"id\":\"reply\",\"role\":\"assistant\",\"content\":[{\"type\":\"output_text\",\"text\":\"needle assistant evidence\"}]}}\n"
    )).unwrap();
    fixture.provider(Provider::Codex, &root);
    root
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn cli_index_keeps_assistant_word_search_without_client_model_assets() {
    let fixture = Fixture::new().await;
    let root = source(&fixture);
    let indexed = fixture.json(&["index"]);
    assert_eq!(indexed["uploaded_sources"], 1);
    assert_eq!(indexed["rejected_sources"], 0);
    assert!(indexed["history_revision"].as_u64().unwrap() > 0);
    std::fs::remove_dir_all(root).unwrap();
    let before = fixture
        .service
        .store
        .history()
        .head(&fixture.service.identity)
        .await
        .unwrap()
        .unwrap();
    let result = fixture.json(&["search", "needle", "--unit", "messages"]);
    assert_eq!(result["results"].as_array().unwrap().len(), 1);
    assert_eq!(result["results"][0]["role"], "assistant");
    let after = fixture
        .service
        .store
        .history()
        .head(&fixture.service.identity)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(after.revision, before.revision);
    assert!(!fixture.path().join("absent-models").exists());
    fixture.cleanup().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn unchanged_index_does_not_load_client_models_or_reupload_sources() {
    let fixture = Fixture::new().await;
    source(&fixture);
    create_valid_model_marker(&fixture.path().join("absent-models"));
    assert_eq!(fixture.json(&["index"])["uploaded_sources"], 1);
    for _ in 0..2 {
        let indexed = fixture.json(&["index"]);
        assert_eq!(indexed["uploaded_sources"], 0);
        assert_eq!(indexed["unchanged_sources"], 1);
        assert_eq!(indexed["incomplete_scans"], 0);
        assert_eq!(fixture.json(&["status"])["ready"], true);
    }
    assert_eq!(fixture.json(&["index", "--reread"])["uploaded_sources"], 1);
    fixture.cleanup().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn offline_index_retains_delivery_state_and_recovers_when_service_returns() {
    use std::sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    };
    let fixture = Fixture::new().await;
    let root = source(&fixture);
    let online = Arc::new(AtomicBool::new(false));
    let available = online.clone();
    let target = fixture.service.url.clone();
    let proxy = axum::Router::new().fallback(move |request: axum::extract::Request| {
        let target = target.clone();
        let online = available.clone();
        async move {
            if !online.load(Ordering::SeqCst) {
                return axum::http::Response::builder()
                    .status(503)
                    .body(axum::body::Body::empty())
                    .unwrap();
            }
            let (parts, body) = request.into_parts();
            let body = axum::body::to_bytes(body, 2 * 1024 * 1024).await.unwrap();
            let response = reqwest::Client::new()
                .request(parts.method, format!("{target}{}", parts.uri))
                .headers(parts.headers)
                .body(body)
                .send()
                .await
                .unwrap();
            axum::http::Response::builder()
                .status(response.status())
                .body(axum::body::Body::from(response.bytes().await.unwrap()))
                .unwrap()
        }
    });
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    let task = tokio::spawn(async move { axum::serve(listener, proxy).await.unwrap() });
    fixture.configure(|configuration| {
        configuration["server"]["api_url"] = url.into();
    });
    let output = fixture
        .command(&["index"])
        .timeout(HANG_GUARD)
        .output()
        .unwrap();
    assert!(!output.status.success());
    let last = output
        .stderr
        .split(|byte| *byte == b'\n')
        .rfind(|line| !line.is_empty())
        .unwrap();
    let error: Value = serde_json::from_slice(last).unwrap();
    assert_eq!(error["error"]["kind"], "shared-index", "{error}");
    assert!(root.join("session.jsonl").exists());
    assert!(fixture.path().join("ingestion").is_dir());
    assert!(!fixture.path().join("absent-models").exists());
    online.store(true, Ordering::SeqCst);
    assert_eq!(fixture.json(&["index"])["uploaded_sources"], 1);
    assert_eq!(
        fixture.json(&["search", "needle"])["results"]
            .as_array()
            .unwrap()
            .len(),
        1
    );
    task.abort();
    fixture.cleanup().await;
}
