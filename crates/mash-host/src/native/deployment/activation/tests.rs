use super::*;
use tokio::io::{AsyncReadExt, AsyncWriteExt};

fn fixture(port: u16) -> tempfile::TempDir {
    let directory = tempfile::tempdir().unwrap();
    let layout = Layout::new(directory.path());
    layout.create().unwrap();
    std::fs::write(
        directory.path().join(crate::SETTINGS),
        crate::native::tests::SETTINGS_TEXT.replace("MASH_PORT=8787", &format!("MASH_PORT={port}")),
    )
    .unwrap();
    let receipt = DeploymentGate {
        revision: "a".repeat(40),
        operation: "b".repeat(32),
        probe_token: "c".repeat(64),
        phase: DeploymentPhase::Pending,
    };
    platform::durable::replace(
        &layout.root.join("deployment/gate.json"),
        &serde_json::to_vec(&receipt).unwrap(),
    )
    .unwrap();
    directory
}

fn body(metadata: &str) -> String {
    serde_json::json!({"group_id":"personal", "nodes":[{
        "node_id":"desktop", "instance":"test", "revision":1,
        "last_synced_at":null,"last_updated_at":null,"chats":1,"messages":2,
        "artifacts":{"metadata":metadata,"lexical":"ready","dense":"disabled"}
    }]})
    .to_string()
}

async fn server(response: String) -> (u16, tokio::task::JoinHandle<()>) {
    server_with_proof(response, true).await
}

async fn server_with_proof(response: String, proof: bool) -> (u16, tokio::task::JoinHandle<()>) {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let task = tokio::spawn(async move {
        let (mut socket, _) = listener.accept().await.unwrap();
        let mut bytes = vec![0_u8; 8192];
        let mut size = 0;
        while !bytes[..size].windows(4).any(|window| window == b"\r\n\r\n") {
            let count = socket.read(&mut bytes[size..]).await.unwrap();
            assert!(count > 0);
            size += count;
        }
        let request = std::str::from_utf8(&bytes[..size]).unwrap();
        assert!(request.contains("authorization: Bearer machine-secret"));
        if proof {
            assert!(request.contains(&format!("x-mash-deployment-probe: {}", "c".repeat(64))));
        } else {
            assert!(!request.contains("x-mash-deployment-probe:"));
        }
        assert!(request.contains(&format!(
            "x-mash-protocol: {}\r\n",
            if proof {
                mash_model::service_protocol::PROTOCOL
            } else {
                mash_model::service_protocol::OLDEST_CLIENT
            }
        )));
        assert_eq!(request.matches("x-mash-protocol:").count(), 1);
        assert!(request.contains(&format!(
            "x-mash-version: {}\r\n",
            mash_protocol::shared::client::window::VERSION
        )));
        assert!(request.starts_with("GET /v1/freshness "));
        socket.write_all(response.as_bytes()).await.unwrap();
    });
    (port, task)
}

fn response(status: u16, revision: &str, body: &str) -> String {
    format!(
        "HTTP/1.1 {status} Test\r\nx-mash-deployment-revision: {revision}\r\nx-mash-deployment-operation: {}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        "b".repeat(32),
        body.len()
    )
}

#[tokio::test]
async fn successful_probe_does_not_promote_and_activation_is_durable() {
    let (port, server) = server(response(200, &"a".repeat(40), &body("ready"))).await;
    let directory = fixture(port);
    let checked = run(
        Action::Probe,
        directory.path(),
        &"a".repeat(40),
        &"b".repeat(32),
    )
    .await
    .unwrap();
    assert!(checked.phase == DeploymentPhase::Pending);
    server.await.unwrap();
    let (port, server) = self::server(response(200, &"a".repeat(40), &body("ready"))).await;
    std::fs::write(
        directory.path().join(crate::SETTINGS),
        crate::native::tests::SETTINGS_TEXT.replace("MASH_PORT=8787", &format!("MASH_PORT={port}")),
    )
    .unwrap();
    let activated = run(
        Action::Activate,
        directory.path(),
        &"a".repeat(40),
        &"b".repeat(32),
    )
    .await
    .unwrap();
    assert!(activated.phase == DeploymentPhase::Active);
    server.await.unwrap();
    // The response can be lost: recovery reads the durable decision without
    // repeating a probe or opening the gate a second time.
    for action in [Action::Inspect, Action::Activate] {
        let recovered = run(action, directory.path(), &"a".repeat(40), &"b".repeat(32))
            .await
            .unwrap();
        assert!(recovered.phase == DeploymentPhase::Active);
        assert!(
            !serde_json::to_string(&recovered)
                .unwrap()
                .contains(&"c".repeat(64))
        );
    }
}

#[tokio::test]
async fn failed_authentication_identity_or_readiness_never_promotes() {
    for answer in [
        response(401, &"a".repeat(40), &body("ready")),
        response(200, &"d".repeat(40), &body("ready")),
        response(200, &"a".repeat(40), &body("ready")).replace(&"b".repeat(32), &"d".repeat(32)),
        response(200, &"a".repeat(40), &body("stale")),
        response(200, &"a".repeat(40), "not JSON"),
    ] {
        let (port, server) = server(answer).await;
        let directory = fixture(port);
        let path = Layout::new(directory.path())
            .root
            .join("deployment/gate.json");
        let before = std::fs::read(&path).unwrap();
        assert!(
            run(
                Action::Activate,
                directory.path(),
                &"a".repeat(40),
                &"b".repeat(32)
            )
            .await
            .is_err()
        );
        server.await.unwrap();
        assert_eq!(std::fs::read(&path).unwrap(), before);
    }
}

#[tokio::test]
async fn configured_dense_search_cannot_be_promoted_as_disabled() {
    let (port, server) = server(response(200, &"a".repeat(40), &body("ready"))).await;
    let directory = fixture(port);
    let settings = directory.path().join(crate::SETTINGS);
    let mut text = std::fs::read_to_string(&settings).unwrap();
    text.push_str("MASH_EMBEDDINGS=local\nMASH_MODELS_DIR=/fixture/not-read\n");
    std::fs::write(settings, text).unwrap();
    assert!(
        run(
            Action::Activate,
            directory.path(),
            &"a".repeat(40),
            &"b".repeat(32)
        )
        .await
        .is_err()
    );
    server.await.unwrap();
    assert!(
        run(
            Action::Inspect,
            directory.path(),
            &"a".repeat(40),
            &"b".repeat(32)
        )
        .await
        .unwrap()
        .phase
            == DeploymentPhase::Pending
    );
}

#[tokio::test]
async fn refused_probe_reports_pending_target_states_without_history_or_secrets() {
    let mut payload: serde_json::Value = serde_json::from_str(&body("ready")).unwrap();
    let node = &mut payload["nodes"][0];
    node["artifacts"]["lexical"] = "stale".into();
    node["artifacts"]["dense"] = "stale".into();
    node["instance"] = "private-instance-never-in-diagnostic".into();
    node["source_coverage"] = serde_json::json!({
        "revision": 123, "interpretation_version": 9,
        "completeness": "pending", "rejected_sources": 0
    });
    let (port, server) = server(response(200, &"a".repeat(40), &payload.to_string())).await;
    let directory = fixture(port);
    let gate = Layout::new(directory.path())
        .root
        .join("deployment/gate.json");
    let before = std::fs::read(&gate).unwrap();
    let error = run(
        Action::Activate,
        directory.path(),
        &"a".repeat(40),
        &"b".repeat(32),
    )
    .await
    .err()
    .unwrap();
    server.await.unwrap();
    let message = &error.error.message;
    for expected in [
        "target=personal/desktop",
        "group_matches=true",
        "node_present=true",
        "metadata=Some(Ready)",
        "lexical=Some(Stale)",
        "dense=Some(Stale)",
        "dense_required=false",
        "source_completeness=Some(Pending)",
        "lexical_current=Some(false)",
        "views_current=Some(false)",
    ] {
        assert!(message.contains(expected), "{message}");
    }
    assert!(message.len() < 512);
    for secret in ["private-instance", "machine-secret", &"c".repeat(64), "123"] {
        assert!(!message.contains(secret));
    }
    assert_eq!(std::fs::read(&gate).unwrap(), before);
}

#[test]
fn readiness_diagnostic_distinguishes_absent_group_node_and_artifacts() {
    let mut freshness: Freshness = serde_json::from_str(&body("ready")).unwrap();
    freshness.group_id = "private-group-never-in-diagnostic".into();
    freshness.nodes[0].artifacts = None;
    let error = readiness_error(&freshness, true);
    assert!(error.error.message.contains("group_matches=false"));
    assert!(error.error.message.contains("metadata=None"));
    assert!(error.error.message.contains("dense_required=true"));
    assert!(!error.error.message.contains("private-group"));
    freshness.nodes.clear();
    let error = readiness_error(&freshness, false);
    assert!(error.error.message.contains("node_present=false"));
    assert!(error.error.message.contains("source_completeness=None"));
}

#[tokio::test]
async fn old_service_readiness_is_read_only_without_gate_or_candidate_headers() {
    for (metadata, dense, ready) in [
        ("ready", false, true),
        ("stale", false, false),
        ("ready", true, false),
    ] {
        let body = body(metadata);
        let answer = format!(
            "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
            body.len()
        );
        let (port, server) = server_with_proof(answer, false).await;
        let directory = fixture(port);
        let layout = Layout::new(directory.path());
        let gate = layout.root.join("deployment/gate.json");
        std::fs::remove_file(&gate).unwrap();
        if dense {
            let settings = directory.path().join(crate::SETTINGS);
            let mut text = std::fs::read_to_string(&settings).unwrap();
            text.push_str("MASH_EMBEDDINGS=local\nMASH_MODELS_DIR=/fixture/not-read\n");
            std::fs::write(settings, text).unwrap();
        }
        let checked = readiness::run(directory.path()).await;
        assert_eq!(checked.is_ok(), ready);
        if let Ok(report) = checked {
            assert_eq!(
                serde_json::to_value(report).unwrap(),
                serde_json::json!({
                    "ready":true,"group":"personal","node":"desktop"
                })
            );
        }
        server.await.unwrap();
        assert!(!gate.exists());
        assert!(!layout.root.join("deployment.lock").exists());
    }
}

#[tokio::test]
async fn inspect_requires_matching_receipt_and_excludes_concurrent_mutations() {
    let directory = fixture(1);
    assert!(
        run(
            Action::Inspect,
            directory.path(),
            &"a".repeat(40),
            &"d".repeat(32)
        )
        .await
        .is_err()
    );
    let held = context(directory.path(), &"a".repeat(40), &"b".repeat(32)).unwrap();
    assert!(
        run(
            Action::Inspect,
            directory.path(),
            &"a".repeat(40),
            &"b".repeat(32)
        )
        .await
        .is_err()
    );
    drop(held);
    let report = run(
        Action::Inspect,
        directory.path(),
        &"a".repeat(40),
        &"b".repeat(32),
    )
    .await
    .unwrap();
    assert!(report.phase == DeploymentPhase::Pending);
}
