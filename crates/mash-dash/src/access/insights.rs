use std::sync::Arc;

#[tokio::test]
async fn analytics_post_routes_reach_handlers_behind_origin_and_sign_in_checks() {
    const TOKEN: &str = "0123456789abcdef0123456789abcdef";
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let paths = crate::core::Paths::default();
    let state = Arc::new(crate::Dash {
        console: crate::mcp::console::Console::new(paths.clone()),
        paths,
        hosts: super::allowed_hosts(address),
        loopback: false,
        access: super::Access::new(Some(TOKEN)),
        model_work: Arc::new(tokio::sync::Semaphore::new(0)),
        services: crate::services::Services::load(None).unwrap(),
        live: crate::live::Live::new(None),
        questions: Arc::new(tokio::sync::Semaphore::new(2)),
        reflections: crate::insights::Writings::default(),
    });
    let server =
        tokio::spawn(async move { axum::serve(listener, crate::router(state)).await.unwrap() });
    let client = reqwest::Client::new();
    for (path, message) in [
        ("/api/insights/query", "invalid analytical query"),
        (
            "/api/insights/builder/query",
            "invalid analytical builder request",
        ),
        (
            "/api/insights/builder/inspect",
            "invalid analytical builder request",
        ),
        ("/api/insights/analysis", "invalid analysis request"),
        ("/api/insights/reports", "invalid report request"),
    ] {
        let url = format!("http://{address}{path}");
        let request = || {
            client
                .post(&url)
                .json(&serde_json::json!({"unexpected": true}))
        };
        assert_eq!(
            request().send().await.unwrap().status(),
            reqwest::StatusCode::UNAUTHORIZED
        );
        assert_eq!(
            request()
                .bearer_auth(TOKEN)
                .header("Origin", "https://foreign.invalid")
                .send()
                .await
                .unwrap()
                .status(),
            reqwest::StatusCode::FORBIDDEN
        );
        let response = request().bearer_auth(TOKEN).send().await.unwrap();
        assert_eq!(response.status(), reqwest::StatusCode::BAD_REQUEST);
        let body: serde_json::Value = response.json().await.unwrap();
        assert_eq!(body["error"]["message"], message);
    }
    assert!(super::takes_post("/api/insights/interpret"));
    // The reflection is a read: signed in, on an allowed host, by GET only.
    let reflection = format!("http://{address}/api/insights/reflection?start=2026-11-01");
    assert!(!super::takes_post("/api/insights/reflection"));
    assert_eq!(
        client.get(&reflection).send().await.unwrap().status(),
        reqwest::StatusCode::UNAUTHORIZED
    );
    assert_eq!(
        client
            .get(&reflection)
            .bearer_auth(TOKEN)
            .header("Host", "foreign.invalid")
            .send()
            .await
            .unwrap()
            .status(),
        reqwest::StatusCode::MISDIRECTED_REQUEST
    );
    let response = client
        .get(&reflection)
        .bearer_auth(TOKEN)
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), reqwest::StatusCode::BAD_REQUEST);
    let body: serde_json::Value = response.json().await.unwrap();
    assert_eq!(
        body["error"]["message"],
        "a reflection needs start, end and tz"
    );
    server.abort();
}
