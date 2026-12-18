use super::*;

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
