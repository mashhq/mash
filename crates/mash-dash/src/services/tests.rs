use super::*;
use crate::core::Paths;

pub(super) const TOKEN: &str = "test-services-token-0123456789abcdef";

#[derive(Deserialize)]
struct ServiceMachines {
    machines: Vec<model::Machine>,
}

async fn app(root: &Path) -> (String, tokio::task::JoinHandle<()>) {
    app_named(root, "test-node").await
}

async fn app_named(root: &Path, name: &str) -> (String, tokio::task::JoinHandle<()>) {
    app_signed(root, name, None).await
}

/// A dashboard on loopback, behind `access` when one is given.
pub(super) async fn app_signed(
    root: &Path,
    name: &str,
    access: Option<&str>,
) -> (String, tokio::task::JoinHandle<()>) {
    let config: config::Configuration =
        toml::from_str(&format!("node='{name}'\ntoken_env='UNUSED'\n")).unwrap();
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
            config: Some(node_config),
            ..Paths::default()
        },
        hosts: super::super::allowed_hosts(address),
        loopback: true,
        access: super::super::access::Access::new(access),
        live: super::super::live::Live::new(None),
        questions: Arc::new(tokio::sync::Semaphore::new(2)),
        reflections: crate::insights::Writings::default(),
        model_work: std::sync::Arc::new(tokio::sync::Semaphore::new(1)),
        services: Services {
            config: Some(config),
            token_hash: Some(blake3::hash(TOKEN.as_bytes())),
            directory: Some(root.to_path_buf()),
            plugin_runs: plugin::Runs::default(),
            // Never the real agents: a test puts stand-ins here.
            agent_path: Some(root.join("agents").into_os_string()),
        },
    });
    let handle = tokio::spawn(async move {
        axum::serve(listener, super::super::router(state))
            .await
            .unwrap();
    });
    (format!("http://{address}"), handle)
}

#[tokio::test]
async fn services_http_requires_auth_rejects_cross_origin_and_reports_schema() {
    let root = tempfile::tempdir().unwrap();
    let (url, server) = app(root.path()).await;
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
    assert!(
        machine
            .services
            .iter()
            .all(|service| service.id != "sqlite")
    );
    server.abort();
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
    let root = tempfile::tempdir().unwrap();
    // A stand-in Claude Code CLI that answers every setup call and logs it.
    let agents = root.path().join("agents");
    std::fs::create_dir(&agents).unwrap();
    let fake = agents.join("claude");
    std::fs::write(
        &fake,
        "#!/bin/sh\nprintf '%s\\n' \"$*\" >> \"$(dirname \"$0\")/calls\"\n",
    )
    .unwrap();
    std::fs::set_permissions(&fake, std::fs::Permissions::from_mode(0o755)).unwrap();
    let (url, server) = app(root.path()).await;
    let client = reqwest::Client::new();
    let post = |request: &operations::ActionRequest| {
        client
            .post(format!("{url}/api/services/action"))
            .bearer_auth(TOKEN)
            .json(request)
            .send()
    };
    let request = operations::ActionRequest {
        machine: "test-node".into(),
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
    // plugins, is refused before anything runs. Other computers cannot be targets.
    for (machine, service, revision) in [
        ("other-node", plugin::TARGET, crate::build_revision()),
        ("test-node", "managed-watcher", crate::build_revision()),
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
}

// A machine where no agent CLI can be found says where it looked; the person
// then has only the manual steps, because the plugins come through the CLIs.
#[tokio::test]
async fn services_reinstall_plugin_without_an_agent_says_where_it_looked() {
    let root = tempfile::tempdir().unwrap();
    let (url, server) = app(root.path()).await;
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

#[tokio::test]
async fn services_are_local_only_and_fleet_routes_are_absent() {
    let root = tempfile::tempdir().unwrap();
    let (url, server) = app(root.path()).await;
    let client = reqwest::Client::new();
    let report: ServiceMachines = client
        .get(format!("{url}/api/services"))
        .bearer_auth(TOKEN)
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(report.machines.len(), 1);
    assert_eq!(report.machines[0].id, "test-node");
    let response = client
        .post(format!("{url}/api/services/fleet/jobs"))
        .bearer_auth(TOKEN)
        .json(&serde_json::json!({"action": "deploy"}))
        .send()
        .await
        .unwrap();
    // Unknown POST paths reach only the read-only asset fallback.
    assert_eq!(response.status(), StatusCode::METHOD_NOT_ALLOWED);
    for path in [
        "installation?machine=other",
        "operations?machine=other",
        "log?machine=other&service=watcher",
        "fleet",
        "fleet/jobs",
    ] {
        let response = client
            .get(format!("{url}/api/services/{path}"))
            .bearer_auth(TOKEN)
            .send()
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::NOT_FOUND, "{path}");
    }
    let response = client
        .post(format!("{url}/api/services/action"))
        .bearer_auth(TOKEN)
        .json(&operations::ActionRequest {
            machine: "other".into(),
            service: plugin::TARGET.into(),
            action: model::Action::ReinstallPlugin,
            request_id: "00000000-0000-4000-8000-0000000000a3".into(),
            control_revision: crate::build_revision().into(),
        })
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::NOT_FOUND);
    let history: Vec<operations::Operation> = client
        .get(format!("{url}/api/services/operations?machine=test-node"))
        .bearer_auth(TOKEN)
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert!(history.is_empty());
    server.abort();
}
