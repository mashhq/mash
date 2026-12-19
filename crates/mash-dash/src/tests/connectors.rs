use super::review::dashboard;
use serde_json::{Value, json};

const NATIVE_MANIFEST: &str =
    "protocol = 1\n\n[[connectors]]\nid = \"codex\"\nexecutable = \"reader.exe\"\n";

fn stage_native(path: &std::path::Path, revision: u32) {
    let (release, signature) = match revision {
        1 => (
            include_str!("../../../mash-protocol/src/connectors/registry/fixtures/native-1.toml"),
            include_str!(
                "../../../mash-protocol/src/connectors/registry/fixtures/native-1.toml.minisig"
            ),
        ),
        2 => (
            include_str!("../../../mash-protocol/src/connectors/registry/fixtures/native-2.toml"),
            include_str!(
                "../../../mash-protocol/src/connectors/registry/fixtures/native-2.toml.minisig"
            ),
        ),
        _ => unreachable!(),
    };
    std::fs::write(path.join("package.toml"), release).unwrap();
    std::fs::write(path.join("package.toml.minisig"), signature).unwrap();
    std::fs::write(path.join("reader.exe"), "#!/bin/sh\nexit 0\n").unwrap();
    std::fs::write(path.join("connectors.toml"), NATIVE_MANIFEST).unwrap();
}

#[tokio::test]
async fn dashboard_activates_and_updates_a_reviewed_signed_connector() {
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path();
    let config = root.join("config.toml");
    let history = root.join("history");
    std::fs::write(
        &config,
        format!("version = 1\n[providers.codex]\nroots = [{history:?}]\n"),
    )
    .unwrap();
    let package = root.join("connector-inbox/codex");
    std::fs::create_dir_all(&package).unwrap();
    let key = package.join("publisher.pub");
    std::fs::write(
        &key,
        include_str!("../../../mash-protocol/src/connectors/registry/fixtures/native.pub"),
    )
    .unwrap();
    stage_native(&package, 1);
    let address = dashboard(
        crate::Paths {
            config: Some(config),
            ..Default::default()
        },
        true,
        None,
    )
    .await;
    let client = reqwest::Client::new();
    let origin = format!("http://{address}");
    let url = format!("{origin}/api/services/connector-packages");
    let offers = || async {
        client
            .get(&url)
            .send()
            .await
            .unwrap()
            .json::<Value>()
            .await
            .unwrap()
    };
    let activate = |review: Value| {
        let request = client
            .post(&url)
            .header("Origin", &origin)
            .json(&json!({"id":"codex","review":review}));
        async move { request.send().await.unwrap() }
    };
    let first = offers().await;
    assert_eq!(first["packages"][0]["roots"], json!([history]));
    let review = first["packages"][0]["review"].clone();
    assert_eq!(
        activate(review.clone()).await.status(),
        reqwest::StatusCode::OK
    );
    assert_eq!(
        activate(review).await.status(),
        reqwest::StatusCode::CONFLICT
    );

    std::fs::remove_file(key).unwrap();
    stage_native(&package, 2);
    let update = offers().await;
    assert_eq!(update["packages"][0]["installed_revision"], 1);
    assert_eq!(
        update["packages"][0]["publisher_fingerprint"],
        first["packages"][0]["publisher_fingerprint"]
    );
    assert_eq!(
        activate(update["packages"][0]["review"].clone())
            .await
            .status(),
        reqwest::StatusCode::OK
    );
    assert_eq!(offers().await["packages"], json!([]));
}

#[tokio::test]
async fn staged_connector_route_accepts_no_path_and_requires_service_access() {
    let directory = tempfile::tempdir().unwrap();
    let config = directory.path().join("config.toml");
    std::fs::write(&config, "version = 1\nproviders = {}\n").unwrap();
    let paths = crate::Paths {
        config: Some(config),
        ..Default::default()
    };
    let local = dashboard(paths.clone(), true, Some("connector-test-token")).await;
    let remote = dashboard(paths, false, Some("connector-test-token")).await;
    let client = reqwest::Client::new();
    let url = |address| format!("http://{address}/api/services/connector-packages");
    let post = |address| {
        client
            .post(url(address))
            .json(&json!({"id":"codex","review":"fixture","path":"/tmp"}))
    };
    assert_eq!(
        post(local).send().await.unwrap().status(),
        reqwest::StatusCode::UNAUTHORIZED
    );
    assert_eq!(
        post(remote)
            .bearer_auth("connector-test-token")
            .send()
            .await
            .unwrap()
            .status(),
        reqwest::StatusCode::FORBIDDEN
    );
    assert_eq!(
        post(local)
            .bearer_auth("connector-test-token")
            .header("Origin", "https://other.invalid")
            .send()
            .await
            .unwrap()
            .status(),
        reqwest::StatusCode::FORBIDDEN
    );
    assert_eq!(
        post(local)
            .bearer_auth("connector-test-token")
            .send()
            .await
            .unwrap()
            .status(),
        reqwest::StatusCode::BAD_REQUEST
    );
    let offers: Value = client
        .get(url(local))
        .bearer_auth("connector-test-token")
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(
        offers,
        json!({"editable": true, "packages": [], "rejected": []})
    );
    assert!(!directory.path().join("ingestion").exists());
}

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
