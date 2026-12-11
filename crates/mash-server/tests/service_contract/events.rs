//! Committed history announcements remain group scoped and content free.
use super::*;
#[cfg(feature = "test-support")]
#[tokio::test]
#[ignore = "requires disposable PostgreSQL/Qdrant"]
async fn http_event_hub_bounds_changed_ids_and_stops_open_streams() {
    let directory = tempfile::tempdir().unwrap();
    let service = mash_server::test_support::Service::start(directory.path()).await;
    let token = std::env::var("MASH_TEST_API_TOKEN").unwrap();
    let client = mash_server::test_support::client();
    let listener = client
        .get(format!("{}/v1/events", service.url))
        .bearer_auth(&token)
        .send()
        .await
        .unwrap();
    service
        .store
        .events()
        .announce(&service.identity, 1, std::iter::empty(), false);
    service.store.events().announce(
        &service.identity,
        5,
        (0..=100).map(|index| format!("chat-{index}")),
        false,
    );
    let change = event(listener, Duration::from_secs(10)).await.unwrap();
    assert_eq!(
        change,
        serde_json::json!({
            "node":"machine", "revision":5, "chats":[], "all":true, "records":false
        })
    );
    let mut body = client
        .get(format!("{}/v1/events", service.url))
        .bearer_auth(&token)
        .send()
        .await
        .unwrap()
        .bytes_stream();
    service.store.events().stop();
    tokio::time::timeout(Duration::from_secs(5), async {
        while let Some(Ok(_)) = body.next().await {}
    })
    .await
    .expect("stopping the hub closes existing streams");
    service.cleanup().await;
}

use futures_util::StreamExt;
use std::time::Duration;

async fn event(response: reqwest::Response, wait: Duration) -> Option<serde_json::Value> {
    let mut body = response.bytes_stream();
    let mut text = String::new();
    tokio::time::timeout(wait, async {
        loop {
            if let Some(data) = text.lines().find_map(|line| line.strip_prefix("data:"))
                && text.contains("\n\n")
            {
                return serde_json::from_str(data.trim()).unwrap();
            }
            let chunk = body.next().await.expect("stream ended").unwrap();
            text.push_str(std::str::from_utf8(&chunk).unwrap());
        }
    })
    .await
    .ok()
}

#[tokio::test]
#[ignore = "requires current server binary and disposable PostgreSQL/Qdrant"]
async fn http_events_announce_commits_only_to_the_authenticated_group() {
    let service = Service::start();
    assert_eq!(
        service.get("events", "wrong-token").await.status(),
        StatusCode::UNAUTHORIZED
    );
    let peer = service.get("events", SECOND).await;
    assert_eq!(peer.status(), StatusCode::OK);
    assert_eq!(peer.headers()["content-type"], "text/event-stream");
    assert!(peer.headers().get("content-encoding").is_none());
    let outsider = service.get("events", OTHER).await;
    super::ingestion::seed(&service).await;
    let change = event(peer, Duration::from_secs(10)).await.unwrap();
    assert_eq!(change["node"], "first");
    assert_eq!(change["chats"], serde_json::json!([]));
    assert_eq!(change["all"], true);
    assert_eq!(change["records"], false);
    assert!(change["revision"].as_i64().unwrap() > 0);
    for text in [
        "Please preserve",
        "canonical service",
        "fixture/project",
        "native-session",
    ] {
        assert!(!change.to_string().contains(text));
    }
    assert_eq!(event(outsider, Duration::from_millis(300)).await, None);
    service.cleanup().await;
}

#[tokio::test]
#[ignore = "requires current server binary and disposable PostgreSQL/Qdrant"]
async fn http_process_restart_closes_existing_event_streams() {
    let mut service = Service::start();
    let mut body = service.get("events", FIRST).await.bytes_stream();
    service.restart();
    tokio::time::timeout(Duration::from_secs(5), async {
        while let Some(Ok(_)) = body.next().await {}
    })
    .await
    .expect("old event stream closes after process termination");
    assert_eq!(service.get("events", FIRST).await.status(), StatusCode::OK);
    service.cleanup().await;
}
