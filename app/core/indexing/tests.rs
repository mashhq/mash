use super::*;

#[test]
fn watch_targets_keep_a_healthy_connector_when_another_manifest_is_invalid() {
    let directory = tempfile::tempdir().unwrap();
    let healthy = directory.path().join("healthy");
    let broken = directory.path().join("broken");
    std::fs::create_dir(&healthy).unwrap();
    std::fs::create_dir(&broken).unwrap();
    let executable = if cfg!(windows) {
        "reader.exe"
    } else {
        "reader"
    };
    std::fs::write(healthy.join(executable), b"").unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(
            healthy.join(executable),
            std::fs::Permissions::from_mode(0o700),
        )
        .unwrap();
    }
    std::fs::write(
        healthy.join("connectors.toml"),
        format!("protocol = 1\n[[connectors]]\nid = 'healthy'\nexecutable = {executable:?}\n"),
    )
    .unwrap();
    std::fs::write(broken.join("connectors.toml"), "invalid manifest").unwrap();
    let configuration = directory.path().join("config.toml");
    let root = directory.path();
    std::fs::write(
        &configuration,
        format!(
            "version = 1\nproviders = {{}}\n\
             [connectors.healthy]\npackage = {healthy:?}\nroots = [{root:?}]\n\
             [connectors.broken]\npackage = {broken:?}\nroots = [{root:?}]\n"
        ),
    )
    .unwrap();
    let (_, plan) = watch_targets(&Request {
        paths: super::super::Paths {
            config: Some(configuration),
            ..Default::default()
        },
        operation: Operation::Index(IndexRequest {
            provider: vec![Provider::Custom],
            ..Default::default()
        }),
    })
    .unwrap();
    assert_eq!(plan.len(), 1);
    assert_eq!(plan[0].connector.id, "healthy");
}

#[test]
fn index_options_select_connector_ids_instead_of_provider_groups() {
    let mut configuration = test_configuration(true, true, Some(90));
    configuration.connectors.insert(
        "my-agent".into(),
        config::ConfiguredConnector {
            package: configuration.path.with_file_name("package"),
            roots: vec![configuration.path.with_file_name("history")],
            runtime_paths: Vec::new(),
            legacy_inbox: None,
            signed: None,
        },
    );
    let mut request = IndexRequest {
        connector: vec!["codex".into(), "my-agent".into()],
        ..IndexRequest::default()
    };
    let options = requested_index_options(&configuration, &request).unwrap();
    assert_eq!(
        options.providers.keys().copied().collect::<Vec<_>>(),
        [Provider::Codex]
    );
    assert_eq!(
        packages_for(&configuration, &request).only,
        ["codex", "my-agent"]
    );
    request.connector.push("unknown".into());
    assert!(requested_index_options(&configuration, &request).is_err());
}

fn test_configuration(
    claude_enabled: bool,
    codex_enabled: bool,
    since_days: Option<u32>,
) -> ResolvedConfig {
    let root = std::env::temp_dir().join("mash-cli-options");
    ResolvedConfig {
        embeddings: config::Embeddings::default(),
        reranking: config::Reranking::default(),
        assistant: None,
        decisions: None,
        analytics: config::Analytics::default(),
        records: crate::records::capture::Policy::default(),
        qdrant: config::QdrantConfig::default(),
        attachments: crate::attachments::Configuration::default(),
        redaction: crate::redaction::Settings::default(),

        views: crate::views::config::Configuration::default(),
        path: root.join("config.toml"),
        loaded: true,
        shared: None,
        connectors: std::collections::BTreeMap::new(),
        providers: [
            (Provider::ClaudeCode, claude_enabled, "claude"),
            (Provider::Codex, codex_enabled, "codex"),
        ]
        .into_iter()
        .filter(|(_, enabled, _)| *enabled)
        .map(|(provider, _, name)| (provider, vec![root.join(name)]))
        .collect(),
        since_days,
        parallel_reads: config::DEFAULT_PARALLEL_READS,
        connected_agents: Vec::new(),
        usage: crate::config::Usage::default(),
    }
}

#[test]
fn index_options_validate_deduplicate_and_apply_horizon_precedence() {
    let configuration = test_configuration(true, true, Some(90));
    let selected = resolve_index_options(
        &configuration,
        &[Provider::Codex, Provider::Codex],
        Some(30),
        false,
    )
    .expect("selected options");
    assert!(!selected.providers.contains_key(&Provider::ClaudeCode));
    assert_eq!(selected.providers[&Provider::Codex].len(), 1);
    assert_eq!(selected.since_days, Some(30));

    let all = resolve_index_options(&configuration, &[], None, true).expect("all-history options");
    assert_eq!(all.since_days, None);
    assert!(all.providers.contains_key(&Provider::ClaudeCode));
    assert!(all.providers.contains_key(&Provider::Codex));

    for invalid in [Some(0), Some(36_501)] {
        assert!(resolve_index_options(&configuration, &[], invalid, false).is_err());
    }
    assert!(resolve_index_options(&configuration, &[], Some(1), true).is_err());
    assert_eq!("opencode".parse::<Provider>().unwrap(), Provider::Opencode);
    assert!("unsupported-provider".parse::<Provider>().is_err());
    assert!(
        resolve_index_options(
            &test_configuration(false, true, Some(90)),
            &[Provider::ClaudeCode],
            None,
            false,
        )
        .is_err()
    );
}
