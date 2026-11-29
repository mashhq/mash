use super::*;
use crate::core::Paths;

pub(super) const TOKEN: &str = "test-services-token-0123456789abcdef";

#[derive(Deserialize)]
struct Fleet {
    machines: Vec<model::Machine>,
}

async fn app(root: &Path, peers: Vec<Peer>) -> (String, tokio::task::JoinHandle<()>) {
    app_named(root, peers, "test-node").await
}

async fn app_named(
    root: &Path,
    peers: Vec<Peer>,
    name: &str,
) -> (String, tokio::task::JoinHandle<()>) {
    app_signed(root, peers, name, None).await
}

/// A dashboard on loopback, behind `access` when one is given.
pub(super) async fn app_signed(
    root: &Path,
    peers: Vec<Peer>,
    name: &str,
    access: Option<&str>,
) -> (String, tokio::task::JoinHandle<()>) {
    let config: config::Configuration =
        toml::from_str(&format!("node='{name}'\ntoken_env='UNUSED'\n")).unwrap();
    let database = root.join("silver.sqlite3");
    let connection = rusqlite::Connection::open(&database).unwrap();
    connection.pragma_update(None, "user_version", 999).unwrap();
    drop(connection);
    let node_config = root.join("config.toml");
    std::fs::write(
        &node_config,
        "version=1\nproviders={}\n[qdrant]\nurl='http://127.0.0.1:1'\n",
    )
    .unwrap();
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let state = Arc::new(super::super::Dash {
        console: crate::mcp::console::Console::new(crate::core::Paths::default()),
        paths: Paths {
            db: Some(database),
            config: Some(node_config),
            ..Paths::default()
        },
        hosts: super::super::allowed_hosts(address),
        loopback: true,
        access: super::super::access::Access::new(access),
        shared_only: false,
        live: super::super::live::Live::new(None, None),
        questions: Arc::new(tokio::sync::Semaphore::new(2)),
        model_work: std::sync::Arc::new(tokio::sync::Semaphore::new(1)),
        services: Services {
            fleet_path: root
                .join("fleet.toml")
                .exists()
                .then(|| root.join("fleet.toml")),
            config: Some(config),
            token_hash: Some(blake3::hash(TOKEN.as_bytes())),
            peers,
            directory: Some(root.to_path_buf()),
            plugin_runs: plugin::Runs::default(),
            // Never the real agents: a test puts stand-ins here.
            agent_path: Some(root.join("agents").into_os_string()),
            client: reqwest::Client::builder()
                .redirect(reqwest::redirect::Policy::none())
                // A refused loopback connection, as to the unreachable Qdrant
                // configured above, takes about two seconds on Windows, so a
                // peer's report needs longer than that.
                .timeout(std::time::Duration::from_secs(10))
                .build()
                .unwrap(),
        },
    });
    let handle = tokio::spawn(async move {
        axum::serve(listener, super::super::router(state))
            .await
            .unwrap();
    });
    (format!("http://{address}"), handle)
}

fn fleet_fixture(root: &Path) -> mash_fleet::inventory::Inventory {
    let inventory: mash_fleet::inventory::Inventory = serde_json::from_value(serde_json::json!({
        "version": 1,
        "controller": { "node": "test-node", "repository": root, "binary": std::env::current_exe().unwrap(), "jobs": root.join("jobs"), "allow_actions": ["status"] },
        "machines": [{ "id": "test-node", "platform": "linux", "transport": {"kind": "local"} }]
    })).unwrap();
    std::fs::write(
        root.join("fleet.toml"),
        toml::to_string(&inventory).unwrap(),
    )
    .unwrap();
    inventory
}

#[cfg(unix)]
#[tokio::test]
async fn fleet_http_auth_admission_and_duplicate_requests() {
    let root = tempfile::tempdir().unwrap();
    let inventory = fleet_fixture(root.path());
    std::fs::create_dir(root.path().join("tools")).unwrap();
    std::fs::write(root.path().join("tools/fleet.sh"),
        "set -eu\nmkdir \"$MASH_FLEET_JOB_DIRECTORY\"\nprintf 'run\\n' >> \"$MASH_DEPLOY_LOGS/executions\"\nprintf '%s' '{\"state\":\"succeeded\"}' > \"$MASH_FLEET_JOB_DIRECTORY/test-node.json\"\n").unwrap();
    let (url, server) = app(root.path(), vec![]).await;
    let client = reqwest::Client::new();
    let request = mash_fleet::jobs::Request {
        id: "00000000-0000-4000-8000-000000000001".into(),
        action: mash_fleet::inventory::Action::Status,
        targets: vec!["test-node".into()],
        revision: inventory.revision().unwrap(),
    };
    for path in ["/api/services/fleet", "/api/services/fleet/jobs"] {
        assert_eq!(
            client
                .get(format!("{url}{path}"))
                .send()
                .await
                .unwrap()
                .status(),
            StatusCode::UNAUTHORIZED
        );
    }
    let endpoint = format!("{url}/api/services/fleet/jobs");
    assert_eq!(
        client
            .post(&endpoint)
            .json(&request)
            .send()
            .await
            .unwrap()
            .status(),
        StatusCode::UNAUTHORIZED
    );
    assert_eq!(
        client
            .post(&endpoint)
            .bearer_auth(TOKEN)
            .header("origin", "http://evil.test")
            .json(&request)
            .send()
            .await
            .unwrap()
            .status(),
        StatusCode::FORBIDDEN
    );
    assert_eq!(
        client
            .post(&endpoint)
            .bearer_auth(TOKEN)
            .header("x-mash-service-forwarded", "1")
            .json(&request)
            .send()
            .await
            .unwrap()
            .status(),
        StatusCode::FORBIDDEN
    );
    let mut stale = request.clone();
    stale.revision = "stale".into();
    assert_eq!(
        client
            .post(&endpoint)
            .bearer_auth(TOKEN)
            .json(&stale)
            .send()
            .await
            .unwrap()
            .status(),
        StatusCode::CONFLICT
    );
    assert!(!inventory.controller.jobs.exists());
    for _ in 0..2 {
        assert_eq!(
            client
                .post(&endpoint)
                .bearer_auth(TOKEN)
                .header("origin", &url)
                .json(&request)
                .send()
                .await
                .unwrap()
                .status(),
            StatusCode::ACCEPTED
        );
    }
    expect_fleet_job_completed(&client, &endpoint).await;
    assert_eq!(
        std::fs::read_to_string(inventory.controller.jobs.join("executions")).unwrap(),
        "run\n"
    );
    server.abort();
}

#[cfg(unix)]
async fn expect_fleet_job_completed(client: &reqwest::Client, endpoint: &str) {
    tokio::time::timeout(std::time::Duration::from_secs(10), async {
        loop {
            let jobs: Vec<mash_fleet::jobs::Job> = client
                .get(endpoint)
                .bearer_auth(TOKEN)
                .send()
                .await
                .unwrap()
                .error_for_status()
                .unwrap()
                .json()
                .await
                .unwrap();
            if jobs
                .first()
                .is_some_and(|job| job.outcome != mash_fleet::jobs::Outcome::Running)
            {
                assert_eq!(jobs.len(), 1);
                assert_eq!(jobs[0].outcome, mash_fleet::jobs::Outcome::Succeeded);
                break;
            }
            tokio::time::sleep(std::time::Duration::from_millis(20)).await;
        }
    })
    .await
    .unwrap();
}

#[tokio::test]
async fn fleet_http_rejects_jobs_on_peer_dashboard() {
    let root = tempfile::tempdir().unwrap();
    fleet_fixture(root.path());
    let (url, server) = app_named(root.path(), vec![], "peer-node").await;
    let client = reqwest::Client::new();
    let catalog: serde_json::Value = client
        .get(format!("{url}/api/services/fleet"))
        .bearer_auth(TOKEN)
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(catalog["enabled"], false);
    assert_eq!(
        client
            .get(format!("{url}/api/services/fleet/jobs"))
            .bearer_auth(TOKEN)
            .send()
            .await
            .unwrap()
            .status(),
        StatusCode::FORBIDDEN
    );
    server.abort();
}

// The plugin fix waits for a peer's dashboard to come back on the deployed
// build only where a deploy restarts it: a peer that declares its dashboard
// controllable, never the controller running the job.
#[tokio::test]
async fn fleet_catalog_names_the_peers_whose_dashboard_a_deploy_restarts() {
    let root = tempfile::tempdir().unwrap();
    let dashboard = serde_json::json!({
        "id": "dashboard", "name": "Dashboard", "kind": "dashboard",
        "manager": "systemd_user", "unit": "mash-dash.service", "allow_control": true
    });
    let inventory: mash_fleet::inventory::Inventory = serde_json::from_value(serde_json::json!({
        "version": 1,
        "controller": { "node": "test-node", "repository": root.path(), "binary": std::env::current_exe().unwrap(), "jobs": root.path().join("jobs"), "allow_actions": ["deploy"] },
        "machines": [
            { "id": "test-node", "platform": "linux", "transport": {"kind": "local"}, "services": [dashboard] },
            { "id": "peer", "platform": "linux", "transport": {"kind": "ssh", "host": "peer"}, "services": [dashboard] },
            { "id": "laptop", "platform": "linux", "transport": {"kind": "ssh", "host": "laptop"} }
        ]
    })).unwrap();
    std::fs::write(
        root.path().join("fleet.toml"),
        toml::to_string(&inventory).unwrap(),
    )
    .unwrap();
    let (url, server) = app(root.path(), vec![]).await;
    let catalog: serde_json::Value = reqwest::Client::new()
        .get(format!("{url}/api/services/fleet"))
        .bearer_auth(TOKEN)
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(catalog["enabled"], true, "{catalog}");
    assert_eq!(catalog["dashboard_restarts"], serde_json::json!(["peer"]));
    server.abort();
}

#[tokio::test]
async fn services_http_requires_auth_rejects_cross_origin_and_reports_schema() {
    let root = tempfile::tempdir().unwrap();
    let (url, server) = app(root.path(), vec![]).await;
    let client = reqwest::Client::new();
    assert_eq!(
        client
            .get(format!("{url}/api/services"))
            .send()
            .await
            .unwrap()
            .status(),
        StatusCode::UNAUTHORIZED
    );
    assert_eq!(
        client
            .get(format!(
                "{url}/api/services/log?machine=test-node&service=sqlite"
            ))
            .send()
            .await
            .unwrap()
            .status(),
        StatusCode::UNAUTHORIZED
    );
    let request = operations::ActionRequest {
        control_revision: "fixture".into(),
        machine: "test-node".into(),
        service: "sqlite".into(),
        action: model::Action::Restart,
        request_id: "12345678-1234-1234-1234-123456789abc".into(),
    };
    assert_eq!(
        client
            .post(format!("{url}/api/services/action"))
            .json(&request)
            .send()
            .await
            .unwrap()
            .status(),
        StatusCode::UNAUTHORIZED
    );
    assert_eq!(
        client
            .post(format!("{url}/api/services/action"))
            .bearer_auth(TOKEN)
            .header("origin", "http://evil.test")
            .json(&request)
            .send()
            .await
            .unwrap()
            .status(),
        StatusCode::FORBIDDEN
    );
    assert_eq!(
        client
            .post(format!("{url}/api/services/action"))
            .bearer_auth(TOKEN)
            .json(&request)
            .send()
            .await
            .unwrap()
            .status(),
        StatusCode::NOT_FOUND
    );
    let machine: model::Machine = client
        .get(format!("{url}/api/services/local"))
        .bearer_auth(TOKEN)
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(machine.id, "test-node");
    let database = machine.services.iter().find(|s| s.id == "sqlite").unwrap();
    assert_eq!(database.state, model::State::Failed);
    assert_eq!(database.actions, []);
    assert_eq!(
        database.compatibility.as_ref().unwrap().database_schema,
        Some(999)
    );
    let db = rusqlite::Connection::open(root.path().join("silver.sqlite3")).unwrap();
    assert_eq!(
        db.pragma_query_value(None, "user_version", |r| r.get::<_, i64>(0))
            .unwrap(),
        999
    );
    server.abort();
}

#[tokio::test]
async fn services_remote_failures_are_unknown_and_forwarding_cannot_loop() {
    let root = tempfile::tempdir().unwrap();
    let (url, server) = app(
        root.path(),
        vec![Peer {
            id: "offline".into(),
            url: "http://127.0.0.1:1".into(),
            token: Some(TOKEN.into()),
        }],
    )
    .await;
    let client = reqwest::Client::new();
    let fleet: Fleet = client
        .get(format!("{url}/api/services"))
        .bearer_auth(TOKEN)
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    let remote = fleet.machines.iter().find(|m| m.id == "offline").unwrap();
    assert!(!remote.reachable);
    assert!(remote.services.is_empty());
    assert_ne!(remote.warnings, [] as [String; 0]);
    assert_eq!(
        client
            .get(format!("{url}/api/services/operations?machine=offline"))
            .bearer_auth(TOKEN)
            .header("x-mash-service-forwarded", "1")
            .send()
            .await
            .unwrap()
            .status(),
        StatusCode::CONFLICT
    );
    server.abort();
}

#[tokio::test]
async fn services_installation_reports_local_setup_and_forwards_to_the_named_peer() {
    let remote_root = tempfile::tempdir().unwrap();
    let (remote_url, remote) = app_named(remote_root.path(), vec![], "remote-node").await;
    let root = tempfile::tempdir().unwrap();
    let peer = |id: &str, url: &str| Peer {
        id: id.into(),
        url: url.into(),
        token: Some(TOKEN.into()),
    };
    let (url, server) = app(
        root.path(),
        vec![
            peer("remote-node", &remote_url),
            peer("offline", "http://127.0.0.1:1"),
        ],
    )
    .await;
    let client = reqwest::Client::new();
    let get = |machine: &'static str, forwarded: bool| {
        let mut request = client
            .get(format!("{url}/api/services/installation?machine={machine}"))
            .bearer_auth(TOKEN);
        if forwarded {
            request = request.header("x-mash-service-forwarded", "1");
        }
        request.send()
    };
    for machine in ["test-node", "remote-node"] {
        let response = get(machine, false).await.unwrap();
        assert_eq!(response.status(), StatusCode::OK, "{machine}");
        let body = response.text().await.unwrap();
        let setup: crate::core::installation::Setup = serde_json::from_str(&body).unwrap();
        // Codex, Claude Code, GitHub Copilot, OpenCode, Antigravity and Cursor.
        assert_eq!(setup.agents.len(), 6, "{machine}");
        assert_ne!(setup.build, "");
        assert!(
            !body.contains("\"path\""),
            "local paths stay on their machine"
        );
    }
    assert_eq!(
        get("offline", false).await.unwrap().status(),
        StatusCode::BAD_GATEWAY
    );
    assert_eq!(
        get("nobody", false).await.unwrap().status(),
        StatusCode::NOT_FOUND
    );
    // A peer answers only for itself, so a forwarded request cannot loop.
    assert_eq!(
        get("remote-node", true).await.unwrap().status(),
        StatusCode::CONFLICT
    );
    assert_eq!(
        client
            .get(format!("{url}/api/services/installation?machine=test-node"))
            .send()
            .await
            .unwrap()
            .status(),
        StatusCode::UNAUTHORIZED
    );
    server.abort();
    remote.abort();
}

#[tokio::test]
async fn services_remote_reports_keep_identity_and_private_credentials() {
    let remote_root = tempfile::tempdir().unwrap();
    let (remote_url, remote) = app_named(remote_root.path(), vec![], "remote-node").await;
    let root = tempfile::tempdir().unwrap();
    let (url, server) = app(
        root.path(),
        vec![Peer {
            id: "remote-node".into(),
            url: remote_url,
            token: Some(TOKEN.into()),
        }],
    )
    .await;
    let response = reqwest::Client::new()
        .get(format!("{url}/api/services"))
        .bearer_auth(TOKEN)
        .send()
        .await
        .unwrap()
        .text()
        .await
        .unwrap();
    assert!(!response.contains(TOKEN));
    let fleet: Fleet = serde_json::from_str(&response).unwrap();
    let peer = fleet
        .machines
        .iter()
        .find(|machine| machine.id == "remote-node")
        .unwrap();
    assert!(peer.reachable);
    assert_eq!(
        peer.services
            .iter()
            .find(|s| s.id == "sqlite")
            .unwrap()
            .state,
        model::State::Failed
    );
    let history: Vec<operations::Operation> = reqwest::Client::new()
        .get(format!("{url}/api/services/operations?machine=remote-node"))
        .bearer_auth(TOKEN)
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(history.len(), 0);
    server.abort();
    remote.abort();
}

/// Own a disposable service supplied by the test runner; never point this at a
/// real Mash unit. Run under the shared test slice with a bounded service.
#[tokio::test]
#[ignore = "requires MASH_TEST_SERVICE_UNIT naming a disposable mash-control-test-* systemd user unit"]
async fn services_real_systemd_start_stop_restart_and_receipt_replay() {
    let unit = std::env::var("MASH_TEST_SERVICE_UNIT").expect("disposable unit required");
    assert!(unit.starts_with("mash-control-test-") && unit.ends_with(".service"));
    let service = config::Service {
        interrupt_after_command: false,
        id: "fixture".into(),
        name: "Disposable test process".into(),
        kind: config::Kind::Watcher,
        manager: config::Manager::SystemdUser,
        unit,
        plist: None,
        log: None,
        allow_control: true,
    };
    let root = tempfile::tempdir().unwrap();
    for (index, action) in [
        model::Action::Stop,
        model::Action::Start,
        model::Action::Restart,
        model::Action::Stop,
    ]
    .into_iter()
    .enumerate()
    {
        let request = operations::ActionRequest {
            control_revision: service.control_revision(),
            machine: "fixture".into(),
            service: "managed-fixture".into(),
            action,
            request_id: format!("12345678-1234-1234-1234-{index:012x}"),
        };
        let result = operations::execute(root.path().into(), service.clone(), request.clone())
            .await
            .unwrap();
        assert_eq!(result.outcome, operations::Outcome::Succeeded, "{result:?}");
        let replay = operations::execute(root.path().into(), service.clone(), request)
            .await
            .unwrap();
        assert_eq!(replay.completed_at, result.completed_at);
        assert_eq!(replay.outcome, result.outcome);
    }
    assert_eq!(operations::history(root.path()).unwrap().len(), 4);
    // Leave a real restart's request receipt without its result, then retry the
    // same ID. A second restart would change MainPID.
    let started = super::manager::action(&service, model::Action::Start)
        .await
        .unwrap();
    assert!(started.success);
    let mut interrupted = service.clone();
    interrupted.interrupt_after_command = true;
    let request = operations::ActionRequest {
        machine: "fixture".into(),
        service: "managed-fixture".into(),
        action: model::Action::Restart,
        request_id: "12345678-1234-1234-1234-000000000099".into(),
        control_revision: service.control_revision(),
    };
    assert!(
        operations::execute(root.path().into(), interrupted.clone(), request.clone())
            .await
            .unwrap_err()
            .contains("Simulated interruption")
    );
    let before = super::manager::status(&service).await.unwrap().1;
    let replay = operations::execute(root.path().into(), interrupted, request)
        .await
        .unwrap();
    assert_eq!(replay.outcome, operations::Outcome::Unknown);
    assert_eq!(super::manager::status(&service).await.unwrap().1, before);
    assert!(
        super::manager::action(&service, model::Action::Stop)
            .await
            .unwrap()
            .success
    );
}

#[cfg(unix)]
#[tokio::test]
async fn services_reinstall_plugin_runs_setup_once_on_the_named_machine() {
    use std::os::unix::fs::PermissionsExt;
    let remote_root = tempfile::tempdir().unwrap();
    // A stand-in Claude Code CLI that answers every setup call and logs it.
    let agents = remote_root.path().join("agents");
    std::fs::create_dir(&agents).unwrap();
    let fake = agents.join("claude");
    std::fs::write(
        &fake,
        "#!/bin/sh\nprintf '%s\\n' \"$*\" >> \"$(dirname \"$0\")/calls\"\n",
    )
    .unwrap();
    std::fs::set_permissions(&fake, std::fs::Permissions::from_mode(0o755)).unwrap();
    let (remote_url, remote) = app_named(remote_root.path(), vec![], "remote-node").await;
    let root = tempfile::tempdir().unwrap();
    let (url, server) = app(
        root.path(),
        vec![Peer {
            id: "remote-node".into(),
            url: remote_url,
            token: Some(TOKEN.into()),
        }],
    )
    .await;
    let client = reqwest::Client::new();
    let post = |request: &operations::ActionRequest| {
        client
            .post(format!("{url}/api/services/action"))
            .bearer_auth(TOKEN)
            .json(request)
            .send()
    };
    let request = operations::ActionRequest {
        machine: "remote-node".into(),
        service: plugin::TARGET.into(),
        action: model::Action::ReinstallPlugin,
        request_id: "00000000-0000-4000-8000-0000000000a1".into(),
        control_revision: crate::build_revision().into(),
    };
    let response = post(&request).await.unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    let admitted: operations::Operation = response.json().await.unwrap();
    assert_eq!(admitted.request, request);
    let finished = async {
        loop {
            let history: Vec<operations::Operation> = client
                .get(format!("{url}/api/services/operations?machine=remote-node"))
                .bearer_auth(TOKEN)
                .send()
                .await
                .unwrap()
                .json()
                .await
                .unwrap();
            if let Some(run) = history
                .into_iter()
                .find(|run| run.request == request && run.outcome != operations::Outcome::Pending)
            {
                return run;
            }
            tokio::time::sleep(std::time::Duration::from_millis(50)).await;
        }
    };
    let run = tokio::time::timeout(std::time::Duration::from_secs(20), finished)
        .await
        .unwrap();
    assert_eq!(
        run.outcome,
        operations::Outcome::Succeeded,
        "{}",
        run.message
    );
    assert!(run.message.contains("Claude Code"), "{}", run.message);
    // A replayed request reads its record; it does not run init again.
    let replay: operations::Operation = post(&request).await.unwrap().json().await.unwrap();
    assert_eq!(replay.outcome, operations::Outcome::Succeeded);
    // Setup ran in the dashboard and reached the agent through its own CLI,
    // once: no `mash init` process was started.
    let calls = std::fs::read_to_string(agents.join("calls")).unwrap();
    assert_eq!(calls.matches("mcp get mash").count(), 1, "{calls}");
    assert!(!calls.contains("init"), "{calls}");
    // A setup checked by another build, or a target other than the agent
    // plugins, is refused before anything runs, here or on the peer.
    for (machine, service, revision) in [
        ("remote-node", plugin::TARGET, "another-build"),
        ("remote-node", "managed-watcher", crate::build_revision()),
        ("test-node", plugin::TARGET, "another-build"),
    ] {
        let refused = operations::ActionRequest {
            machine: machine.into(),
            service: service.into(),
            request_id: "00000000-0000-4000-8000-0000000000a2".into(),
            control_revision: revision.into(),
            ..request.clone()
        };
        assert_ne!(
            post(&refused).await.unwrap().status(),
            StatusCode::OK,
            "{machine} {service}"
        );
    }
    let calls = std::fs::read_to_string(agents.join("calls")).unwrap();
    assert_eq!(calls.matches("mcp get mash").count(), 1, "{calls}");
    server.abort();
    remote.abort();
}

// A machine where no agent CLI can be found says where it looked; the person
// then has only the manual steps, because the plugins come through the CLIs.
#[tokio::test]
async fn services_reinstall_plugin_without_an_agent_says_where_it_looked() {
    let root = tempfile::tempdir().unwrap();
    let (url, server) = app(root.path(), vec![]).await;
    let client = reqwest::Client::new();
    let request = operations::ActionRequest {
        machine: "test-node".into(),
        service: plugin::TARGET.into(),
        action: model::Action::ReinstallPlugin,
        request_id: "00000000-0000-4000-8000-0000000000b1".into(),
        control_revision: crate::build_revision().into(),
    };
    let response = client
        .post(format!("{url}/api/services/action"))
        .bearer_auth(TOKEN)
        .json(&request)
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    let finished = async {
        loop {
            let history: Vec<operations::Operation> = client
                .get(format!("{url}/api/services/operations?machine=test-node"))
                .bearer_auth(TOKEN)
                .send()
                .await
                .unwrap()
                .json()
                .await
                .unwrap();
            if let Some(run) = history
                .into_iter()
                .find(|run| run.request == request && run.outcome != operations::Outcome::Pending)
            {
                return run;
            }
            tokio::time::sleep(std::time::Duration::from_millis(50)).await;
        }
    };
    let run = tokio::time::timeout(std::time::Duration::from_secs(20), finished)
        .await
        .unwrap();
    assert_eq!(run.outcome, operations::Outcome::Failed);
    assert!(
        run.message.contains("login shell's PATH"),
        "{}",
        run.message
    );
    server.abort();
}
