use super::{Change, Live, MAX_CHATS, Pace};
use futures_util::StreamExt;
use std::time::Duration;

const TOKEN: &str = "0123456789abcdef0123456789abcdef";

async fn serve(
    live: Live,
    token: Option<&str>,
) -> (std::net::SocketAddr, tokio::task::JoinHandle<()>) {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let app = super::super::router(std::sync::Arc::new(super::Dash {
        console: crate::mcp::console::Console::new(crate::core::Paths::default()),
        paths: crate::core::Paths::default(),
        hosts: super::super::allowed_hosts(address),
        loopback: token.is_none(),
        access: super::super::access::Access::new(token),
        model_work: std::sync::Arc::new(tokio::sync::Semaphore::new(0)),
        services: super::super::services::Services::load(None).unwrap(),
        live,
        questions: std::sync::Arc::new(tokio::sync::Semaphore::new(2)),
        reflections: crate::insights::Writings::default(),
    }));
    let server = tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    (address, server)
}

/// Reads the stream until `wanted` appears in it.
async fn read_until(response: reqwest::Response, wanted: &str) -> String {
    let mut body = response.bytes_stream();
    let mut text = String::new();
    tokio::time::timeout(Duration::from_secs(20), async {
        // A wanted field counts once the blank line that ends its event has arrived.
        while !text
            .find(wanted)
            .is_some_and(|start| text[start..].contains("\n\n"))
        {
            let chunk = body.next().await.expect("the stream ended").unwrap();
            text.push_str(std::str::from_utf8(&chunk).unwrap());
        }
    })
    .await
    .unwrap_or_else(|_| panic!("no {wanted:?} in {text:?}"));
    text
}

#[tokio::test]
async fn a_reachable_dashboard_streams_only_after_sign_in_and_to_its_own_host() {
    let (address, server) = serve(Live::new(None), Some(TOKEN)).await;
    let client = reqwest::Client::new();
    let url = format!("http://{address}/api/events");
    let stranger = client.get(&url).send().await.unwrap();
    assert_eq!(stranger.status(), reqwest::StatusCode::UNAUTHORIZED);
    let elsewhere = client
        .get(&url)
        .bearer_auth(TOKEN)
        .header("Host", "attacker.invalid")
        .send()
        .await
        .unwrap();
    assert_eq!(elsewhere.status(), reqwest::StatusCode::MISDIRECTED_REQUEST);
    let post = client.post(&url).bearer_auth(TOKEN).send().await.unwrap();
    assert_eq!(post.status(), reqwest::StatusCode::METHOD_NOT_ALLOWED);
    let signed_in = client.get(&url).bearer_auth(TOKEN).send().await.unwrap();
    assert_eq!(signed_in.status(), reqwest::StatusCode::OK);
    assert_eq!(signed_in.headers()["content-type"], "text/event-stream");
    server.abort();
}

#[tokio::test]
async fn streams_are_capped_and_a_closed_one_frees_its_place() {
    let pace = Pace {
        idle_check: Duration::from_millis(50),
        heartbeat: Duration::from_millis(50),
    };
    let live = Live::paced(None, pace, 2);
    let (address, server) = serve(live, None).await;
    let url = format!("http://{address}/api/events");
    let first = reqwest::get(&url).await.unwrap();
    let second = reqwest::get(&url).await.unwrap();
    assert_eq!(second.status(), reqwest::StatusCode::OK);
    let third = reqwest::get(&url).await.unwrap();
    assert_eq!(third.status(), reqwest::StatusCode::SERVICE_UNAVAILABLE);
    assert_eq!(third.headers()["retry-after"], "30");
    drop(first);
    // The server notices the closed connection when it next writes a heartbeat.
    let mut status = reqwest::StatusCode::SERVICE_UNAVAILABLE;
    for _ in 0..100 {
        status = reqwest::get(&url).await.unwrap().status();
        if status == reqwest::StatusCode::OK {
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    assert_eq!(status, reqwest::StatusCode::OK);
    drop(second);
    server.abort();
}

#[tokio::test]
async fn every_machine_is_passed_on_and_a_lost_upstream_means_reread() {
    // A server that says two things and hangs up, every time.
    let upstream = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let api_url = format!("http://{}", upstream.local_addr().unwrap());
    let said = axum::Router::new().route(
        "/v1/events",
        axum::routing::get(|headers: axum::http::HeaderMap| async move {
            assert!(headers.contains_key("authorization"));
            (
                [("content-type", "text/event-stream")],
                concat!(
                    ": hello\n\n",
                    "event: change\ndata: {\"node\":\"here\",\"revision\":3,\"chats\":[\"mine\"],\"all\":false}\n\n",
                    "event: change\ndata: {\"node\":\"there\",\"revision\":7,\"chats\":[\"theirs\"],\"all\":false,\"records\":true}\n\n",
                    "data: <script>\n\n",
                ),
            )
        }),
    );
    let shared = tokio::spawn(async move { axum::serve(upstream, said).await.unwrap() });
    let config = crate::config::SharedConfig {
        group_id: "group".into(),
        node_id: "here".into(),
        api_url,
        // Any variable that is always set; the stand-in server takes any token.
        token_env: "MASH_TEST_API_TOKEN".into(),
        publication_redaction: crate::redaction::Policy::ON,
    };
    let live = Live::new(Some(config));
    let (address, server) = serve(live, None).await;
    let response = reqwest::get(format!("http://{address}/api/events"))
        .await
        .unwrap();
    // The second connection is a reconnection.
    let text = read_until(response, "\"all\":true").await;
    let changes: Vec<serde_json::Value> = text
        .lines()
        .filter_map(|line| line.strip_prefix("data:"))
        .map(|data| serde_json::from_str(data.trim()).unwrap())
        .collect();
    assert_eq!(
        changes[1],
        serde_json::json!({"node": "there", "revision": 7, "chats": ["theirs"], "all": false, "records": true})
    );
    assert_eq!(changes[0]["node"], "here");
    assert_eq!(changes[0]["chats"][0], "mine");
    assert_eq!(changes[2]["all"], true);
    assert!(!text.contains("<script>"));
    server.abort();
    shared.abort();
}

#[test]
fn changes_preserve_machine_identity_and_bound_the_chat_list() {
    let line = br#"data: {"node":"here","revision":3,"chats":["mine"],"all":false}"#;
    assert_eq!(
        super::server_change(line).unwrap().node.as_deref(),
        Some("here")
    );
    assert_eq!(super::server_change(b"event: change"), None);
    let chats: Vec<String> = (0..=MAX_CHATS)
        .map(|index| format!("chat-{index}"))
        .collect();
    let data = serde_json::json!({"node": "here", "revision": 4, "chats": chats, "all": false});
    let change = super::server_change(format!("data: {data}").as_bytes()).unwrap();
    assert!(change.all);
    assert_eq!(change.chats, Vec::<String>::new());
}

#[test]
fn the_server_is_retried_after_1s_doubling_to_a_minute() {
    let waits: Vec<u64> = [1, 2, 3, 7, 8, 50]
        .into_iter()
        .map(|failures| super::retry_delay(failures).as_secs())
        .collect();
    assert_eq!(waits, [1, 2, 4, 60, 60, 60]);
}

#[tokio::test]
async fn closing_ends_open_streams() {
    let live = Live::new(None);
    let mut receiver = live.subscribe();
    let mut closed = live.closed.subscribe();
    live.close();
    assert_eq!(super::next(&mut receiver, &mut closed).await, None);
}

#[tokio::test]
async fn a_stream_that_fell_behind_is_told_to_reread_everything() {
    let live = Live::new(None);
    let mut receiver = live.subscribe();
    let mut closed = live.closed.subscribe();
    for revision in 0..=i64::try_from(super::BUFFER).unwrap() {
        let _ = live.changes.send(Change {
            node: None,
            revision,
            chats: vec!["one".into()],
            all: false,
            records: false,
        });
    }
    let change = super::next(&mut receiver, &mut closed).await.unwrap();
    assert!(change.all);
    assert_eq!(change.chats, Vec::<String>::new());
}
