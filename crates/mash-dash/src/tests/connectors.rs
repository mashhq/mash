use super::review::dashboard;
use serde_json::{Value, json};

#[tokio::test]
async fn connector_changes_require_access_origin_and_current_generation() {
    let directory = tempfile::tempdir().unwrap();
    let config = directory.path().join("config.toml");
    let roots = directory.path();
    std::fs::write(
        &config,
        format!("version = 1\n[providers.codex]\nroots = [{roots:?}]\n"),
    )
    .unwrap();
    let paths = crate::Paths {
        config: Some(config),
        ..Default::default()
    };
    let private = dashboard(paths.clone(), true, Some("connector-test-token")).await;
    let open = dashboard(paths, false, Some("connector-test-token")).await;
    let client = reqwest::Client::new();
    let send = |address| {
        client
            .post(format!("http://{address}/api/services/connectors"))
            .json(&json!({"id": "codex", "action": "disable", "generation": 0}))
    };
    assert_eq!(
        send(private).send().await.unwrap().status(),
        reqwest::StatusCode::UNAUTHORIZED
    );
    assert_eq!(
        send(open)
            .bearer_auth("connector-test-token")
            .send()
            .await
            .unwrap()
            .status(),
        reqwest::StatusCode::FORBIDDEN
    );
    let signed = || send(private).bearer_auth("connector-test-token");
    assert_eq!(
        signed()
            .header("Origin", "https://other.invalid")
            .send()
            .await
            .unwrap()
            .status(),
        reqwest::StatusCode::FORBIDDEN
    );
    assert!(!directory.path().join("ingestion").exists());
    let result = signed()
        .header("Origin", format!("http://{private}"))
        .send()
        .await
        .unwrap();
    assert_eq!(result.status(), reqwest::StatusCode::OK);
    assert_eq!(
        result.json::<Value>().await.unwrap(),
        json!({"enabled": false, "generation": 1})
    );
    assert_eq!(
        signed().send().await.unwrap().status(),
        reqwest::StatusCode::CONFLICT
    );
}
