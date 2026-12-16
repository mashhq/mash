use super::*;

fn request(index: bool, local_service: LocalService) -> InitRequest {
    InitRequest {
        force: false,
        agents: false,
        index,
        local_service,
        marketplace: crate::core::MARKETPLACE.to_owned(),
        plan: None,
        join: None,
        selected_agents: None,
        backfill_memory: None,
        agent_path: None,
    }
}

#[test]
fn init_starts_a_service_only_to_index_with_nothing_else_named() {
    assert!(starts_service(&request(true, LocalService::Start), false));
    // A service configured elsewhere is used as it is, running or not.
    assert!(!starts_service(&request(true, LocalService::Start), true));
    // `--no-index` needs no service, and `--no-services` forbids one.
    assert!(!starts_service(&request(false, LocalService::Start), false));
    assert!(!starts_service(&request(true, LocalService::Leave), false));
    let mut joining = request(true, LocalService::Start);
    joining.join = Some(crate::shared::join::Join {
        api_url: "http://127.0.0.1:9".into(),
        group_id: "personal".into(),
        node_id: "laptop".into(),
        credential: crate::shared::join::Credential::Token("made-up".into()),
    });
    assert!(!starts_service(&joining, false));
}

#[cfg(unix)]
mod starting {
    use super::*;
    use crate::core::stack::test_support::Fixture;

    fn ran_up(fixture: &Fixture) -> bool {
        fixture.calls().iter().any(|call| call.contains(" up "))
    }

    #[tokio::test]
    async fn init_sets_up_and_starts_the_service_when_none_exists() {
        let fixture = Fixture::new(&["docker"], "none");
        // Nothing is set up, so there is nothing to ask whether it runs.
        let outcome = ensure(&fixture.host, |_| async { unreachable!() })
            .await
            .unwrap();
        assert_eq!(outcome.outcome, ServiceState::Installed);
        assert_eq!(outcome.url, "http://127.0.0.1:8787");
        assert!(outcome.elapsed_ms.is_some());
        assert!(ran_up(&fixture));
        assert!(fixture.host.tokens.exists());
        let report = serde_json::to_value(&outcome).unwrap();
        assert_eq!(report["outcome"], "installed");
        assert!(outcome.sentence().starts_with(
            "Set up and started the Mash service on this computer in 0 s: http://127.0.0.1:8787."
        ));
    }

    #[tokio::test]
    async fn init_starts_a_stopped_service_and_leaves_a_running_one_alone() {
        let fixture = Fixture::new(&["docker"], "none");
        crate::core::stack::start(&fixture.host).await.unwrap();
        let before = fixture.calls().len();
        let running = ensure(&fixture.host, |server| async move {
            assert_eq!(server.api_url, "http://127.0.0.1:8787");
            true
        })
        .await
        .unwrap();
        assert_eq!(running.outcome, ServiceState::AlreadyRunning);
        assert_eq!(
            serde_json::to_value(&running).unwrap(),
            serde_json::json!({"outcome": "already_running", "url": "http://127.0.0.1:8787"})
        );
        // No container runtime was asked anything.
        assert_eq!(fixture.calls().len(), before);
        let stopped = ensure(&fixture.host, |_| async { false }).await.unwrap();
        assert_eq!(stopped.outcome, ServiceState::Started);
        assert!(fixture.calls().len() > before);
        // One an earlier release set up moves to this release on the way.
        std::fs::write(fixture.host.directory.join("VERSION"), "0.0.1\n").unwrap();
        let upgraded = ensure(&fixture.host, |_| async { false }).await.unwrap();
        assert_eq!(upgraded.outcome, ServiceState::Upgraded);
        assert!(upgraded.sentence().starts_with("Upgraded and started"));
    }

    #[tokio::test]
    async fn init_without_a_container_runtime_fails_before_writing_anything() {
        let fixture = Fixture::new(&[], "none");
        let error = ensure(&fixture.host, |_| async { false })
            .await
            .unwrap_err();
        assert_eq!(error.error.kind, crate::ErrorKind::Configuration);
        let message = error.error.message;
        assert!(
            message.contains("neither Docker nor Podman is installed"),
            "{message}"
        );
        assert!(message.contains("docs.docker.com"), "{message}");
        assert!(message.ends_with("run `mash init` again."), "{message}");
        assert!(!fixture.host.directory.exists());
        assert!(!fixture.host.tokens.exists());
        // A runtime that does not answer is named the same way.
        let silent = Fixture::new(&["docker"], "info");
        let message = ensure(&silent.host, |_| async { false })
            .await
            .unwrap_err()
            .error
            .message;
        assert!(message.contains("Docker is installed but is not answering"));
        assert!(message.contains("then run `mash init` again"), "{message}");
        assert!(!silent.host.directory.exists());
    }
}

#[test]
fn only_a_service_configured_elsewhere_keeps_init_from_starting_one() {
    let at = |url: &str| SharedConfig {
        api_url: url.into(),
        ..crate::core::stack::default_connection()
    };
    let here = at("http://127.0.0.1:8788");
    assert!(!elsewhere(None, None));
    assert!(!elsewhere(None, Some(&here)));
    // The configuration `init` wrote for the service on this computer.
    assert!(!elsewhere(Some(&here), Some(&here)));
    assert!(elsewhere(Some(&at("https://mash.example")), Some(&here)));
    assert!(elsewhere(Some(&here), None));
}
