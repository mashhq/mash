use super::*;

fn receipt() -> DeploymentGate {
    DeploymentGate {
        revision: "a".repeat(40),
        operation: "b".repeat(32),
        probe_token: "c".repeat(64),
        phase: DeploymentPhase::Pending,
    }
}

fn write(path: &Path, receipt: &DeploymentGate) {
    platform::durable::replace(path, &serde_json::to_vec(receipt).unwrap()).unwrap();
}

fn request(method: &str, path: &str, token: Option<&str>) -> Request {
    let mut builder = Request::builder().method(method).uri(path);
    if let Some(token) = token {
        builder = builder.header("x-mash-deployment-probe", token);
    }
    builder.body(axum::body::Body::empty()).unwrap()
}

#[tokio::test]
async fn pending_gate_only_passes_authenticated_probe_to_normal_authorization() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("gate.json");
    let receipt = receipt();
    write(&path, &receipt);
    let gate = Gate::open(Some(&path), &receipt.revision).await.unwrap();
    assert_eq!(
        gate.proof(&request("GET", "/v1/freshness", Some(&receipt.probe_token))),
        Some((receipt.revision.clone(), receipt.operation.clone()))
    );
    assert_eq!(gate.proof(&request("GET", "/v1/freshness", None)), None);
    assert!(
        gate.admits(&mut request(
            "GET",
            "/v1/freshness",
            Some(&receipt.probe_token)
        ))
        .await
    );
    for (method, path, token) in [
        ("GET", "/v1/freshness", None),
        ("GET", "/v1/freshness", Some("wrong")),
        ("POST", "/v1/freshness", Some(receipt.probe_token.as_str())),
        ("POST", "/v1/join", Some(receipt.probe_token.as_str())),
        ("GET", "/v1/admin/nodes", Some(receipt.probe_token.as_str())),
        ("POST", "/v1/ingestion", Some(receipt.probe_token.as_str())),
    ] {
        assert!(!gate.admits(&mut request(method, path, token)).await);
    }
    let mut duplicate = request("GET", "/v1/freshness", Some(&receipt.probe_token));
    duplicate.headers_mut().append(
        "x-mash-deployment-probe",
        receipt.probe_token.parse().unwrap(),
    );
    assert!(!gate.admits(&mut duplicate).await);
}

#[tokio::test]
async fn missing_corrupt_or_other_operation_receipts_never_release_waiters() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("gate.json");
    let original = receipt();
    assert!(Gate::open(Some(&path), &original.revision).await.is_err());
    write(&path, &original);
    assert!(Gate::open(Some(&path), &"d".repeat(40)).await.is_err());
    let gate = Gate::open(Some(&path), &original.revision).await.unwrap();
    platform::durable::remove_file(&path).unwrap();
    assert!(!gate.active().await);
    platform::durable::replace(&path, b"{}").unwrap();
    assert!(!gate.active().await);
    let mut other = original.clone();
    other.phase = DeploymentPhase::Active;
    other.operation = "d".repeat(32);
    write(&path, &other);
    assert!(!gate.active().await);
    assert!(
        tokio::time::timeout(std::time::Duration::from_millis(20), gate.wait())
            .await
            .is_err()
    );
    other.operation = original.operation;
    other.probe_token = "d".repeat(64);
    write(&path, &other);
    assert!(!gate.active().await);
}

#[tokio::test]
async fn durable_activation_releases_workers_and_survives_restart() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("gate.json");
    let mut receipt = receipt();
    write(&path, &receipt);
    let gate = Gate::open(Some(&path), &receipt.revision).await.unwrap();
    let waiting = tokio::spawn({
        let gate = gate.clone();
        async move { gate.wait().await }
    });
    assert!(!gate.active().await);
    receipt.phase = DeploymentPhase::Active;
    write(&path, &receipt);
    tokio::time::timeout(std::time::Duration::from_secs(2), waiting)
        .await
        .unwrap()
        .unwrap();
    let restarted = Gate::open(Some(&path), &receipt.revision).await.unwrap();
    assert!(
        restarted
            .admits(&mut request("POST", "/v1/ingestion", None))
            .await
    );
    // Promotion is one-way in this process; controller recovery must read its
    // durable receipt instead of treating a missing acknowledgement as failure.
    platform::durable::remove_file(&path).unwrap();
    assert!(gate.active().await);
    assert!(Gate::open(Some(&path), &receipt.revision).await.is_err());
    assert!(Gate::default().active().await);
}
