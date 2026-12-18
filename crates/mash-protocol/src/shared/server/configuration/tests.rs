#[test]
fn durable_memory_is_default_and_profiles_are_strict() {
    let default: super::Configuration =
        toml::from_str("version=1\ndatabase_url_env='MASH_TEST_DATABASE_URL'\nanalytics_database_url_env='MASH_TEST_ANALYTICS_DATABASE_URL'\nnodes=[]")
            .unwrap();
    assert_eq!(
        default.qdrant_memory,
        crate::views::qdrant::MemoryTier::Durable
    );
    for profile in ["durable", "cached", "cold"] {
        let text = format!(
            "version=1\ndatabase_url_env='MASH_TEST_DATABASE_URL'\nanalytics_database_url_env='MASH_TEST_ANALYTICS_DATABASE_URL'\nnodes=[]\nqdrant_memory='{profile}'"
        );
        assert!(toml::from_str::<super::Configuration>(&text).is_ok());
    }
    for profile in ["ram", "pinned", "disk"] {
        let text = format!(
            "version=1\ndatabase_url_env='MASH_TEST_DATABASE_URL'\nanalytics_database_url_env='MASH_TEST_ANALYTICS_DATABASE_URL'\nnodes=[]\nqdrant_memory='{profile}'"
        );
        assert!(toml::from_str::<super::Configuration>(&text).is_err());
    }
}
use super::*;

#[test]
fn removed_remote_embeddings_settings_are_rejected() {
    for setting in [
        "[embeddings]\nmodel='test'\ndimensions=384",
        "[redaction]\nremote_embeddings=false",
    ] {
        let error = toml::from_str::<Configuration>(&format!(
            "version=1\ndatabase_url_env='MASH_TEST_DATABASE_URL'\nanalytics_database_url_env='MASH_TEST_ANALYTICS_DATABASE_URL'\nnodes=[]\n{setting}"
        ))
        .err()
        .expect("removed setting");
        assert!(
            error.message().contains("unknown field") || error.message().contains("backend"),
            "{error}"
        );
    }
}

#[test]
fn remote_embeddings_are_configurable() {
    let config: Configuration = toml::from_str(
        "version=1\ndatabase_url_env='MASH_TEST_DATABASE_URL'\nanalytics_database_url_env='MASH_TEST_ANALYTICS_DATABASE_URL'\nnodes=[]\n[embeddings]\nbackend='remote'\nurl='https://example.com/embed'\ntoken_env='MASH_TEST_TOKEN'\ntimeout_seconds=120",
    )
    .unwrap();
    assert!(matches!(
        config.embeddings,
        crate::config::Embeddings::Remote { .. }
    ));
    let default: Configuration =
        toml::from_str("version=1\ndatabase_url_env='MASH_TEST_DATABASE_URL'\nanalytics_database_url_env='MASH_TEST_ANALYTICS_DATABASE_URL'\nnodes=[]")
            .unwrap();
    assert_eq!(default.embeddings, crate::config::Embeddings::default());
}

#[test]
fn redaction_switches_default_on_and_reject_unknown_keys() {
    let default: Configuration =
        toml::from_str("version=1\ndatabase_url_env='MASH_TEST_DATABASE_URL'\nanalytics_database_url_env='MASH_TEST_ANALYTICS_DATABASE_URL'\nnodes=[]")
            .unwrap();
    assert!(default.redaction.responses);
    let off: Configuration =
        toml::from_str("version=1\ndatabase_url_env='MASH_TEST_DATABASE_URL'\nanalytics_database_url_env='MASH_TEST_ANALYTICS_DATABASE_URL'\nnodes=[]\n[redaction]\nresponses=false").unwrap();
    assert!(!off.redaction.responses);
    assert!(
        toml::from_str::<Configuration>("version=1\ndatabase_url_env='MASH_TEST_DATABASE_URL'\nanalytics_database_url_env='MASH_TEST_ANALYTICS_DATABASE_URL'\nnodes=[]\n[redaction]\noutput=false")
            .is_err()
    );
}

#[test]
fn vector_query_policy_is_independent_of_views_build_identity() {
    let default: View = toml::from_str("").unwrap();
    let hnsw: View =
        toml::from_str("[query.vector_search]\nalgorithm = 'hnsw'\nef_runtime = 80").unwrap();
    assert_eq!(
        default.query.vector_search,
        qdrant_index::VectorIndex::Hnsw { ef_runtime: 200 }
    );
    assert_eq!(
        hnsw.query.vector_search,
        qdrant_index::VectorIndex::Hnsw { ef_runtime: 80 }
    );
    assert_eq!(default.build, hnsw.build);
    let exact: View = toml::from_str("[query.vector_search]\nalgorithm = 'exact'").unwrap();
    assert_eq!(
        exact.query.vector_search,
        qdrant_index::VectorIndex::Exact {}
    );
    assert_eq!(default.build, exact.build);
    hnsw.query.vector_search.validate().unwrap();
    let omitted_ef: View = toml::from_str("[query.vector_search]\nalgorithm = 'hnsw'").unwrap();
    assert_eq!(
        omitted_ef.query.vector_search,
        qdrant_index::VectorIndex::Hnsw { ef_runtime: 200 }
    );
}

#[test]
fn group_query_defaults_are_typed_and_reject_unconfigured_groups_before_credentials() {
    let text = "version=1\ndatabase_url_env='MASH_TEST_DATABASE_URL'\nanalytics_database_url_env='MASH_TEST_ANALYTICS_DATABASE_URL'\nnodes=[{group_id='team',node_id='node',token_env='MASH_QUERY_TEST_TOKEN'}]\n[views.query.groups.team]\nalgorithm='hnsw'\nef_runtime=80\n";
    let config: Configuration = toml::from_str(text).unwrap();
    assert_eq!(
        config.views.query.groups["team"],
        qdrant_index::VectorIndex::Hnsw { ef_runtime: 80 }
    );
    assert_eq!(
        config.views.query.vector_search,
        qdrant_index::VectorIndex::default()
    );
    assert_eq!(config.views.build, crate::views::config::Build::default());
    let unknown: Configuration =
        toml::from_str(&text.replace("groups.team", "groups.unknown")).unwrap();
    assert!(
        identities(&unknown)
            .err()
            .unwrap()
            .error
            .message
            .contains("unconfigured group")
    );
    let invalid: Configuration =
        toml::from_str(&text.replace("ef_runtime=80", "ef_runtime=0")).unwrap();
    assert!(
        identities(&invalid)
            .err()
            .unwrap()
            .error
            .message
            .contains("ef_runtime")
    );
}

#[tokio::test]
async fn added_nodes_are_known_by_the_hash_of_their_token_only() {
    use super::super::enrollment;
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("server.toml");
    std::fs::write(
        &path,
        "version=1\ndatabase_url_env='MASH_TEST_DATABASE_URL'\nanalytics_database_url_env='MASH_TEST_ANALYTICS_DATABASE_URL'\nnodes=[]\n",
    )
    .unwrap();
    // Nothing added yet: the configuration alone names no node.
    assert!(identities(&load(&path).await.unwrap()).is_err());
    let token = "0123456789abcdef0123456789abcdef";
    let hash = blake3::hash(token.as_bytes()).to_hex().to_string();
    let now = enrollment::now();
    enrollment::update(&path, |added| {
        let secret = enrollment::add(added, &[], "team", "laptop", now)?;
        enrollment::redeem(added, &secret, &hash, now).unwrap();
        enrollment::add(added, &[], "team", "desktop", now)
    })
    .unwrap();
    let config = load(&path).await.unwrap();
    assert!(has_node(&config, "team", "laptop") && has_node(&config, "team", "desktop"));
    assert!(!has_node(&config, "team", "phone"));
    // The waiting machine is a member with no working token yet.
    let known = identities(&config).unwrap();
    assert_eq!(known.len(), 1);
    assert_eq!(known[&blake3::hash(token.as_bytes())].node_id, "laptop");
    assert_eq!(members(&config).len(), 2);
    // A removed machine stays a member but its token stops working.
    enrollment::update(&path, |added| {
        enrollment::remove(added, "team", "laptop", now)
    })
    .unwrap();
    let config = load(&path).await.unwrap();
    assert!(identities(&config).unwrap().is_empty());
    assert_eq!(members(&config).len(), 2);
    for node in [
        "{group_id='team',node_id='x'}",
        "{group_id='team',node_id='x',token_env='MASH_X',token_hash='00'}",
        "{group_id='team',node_id='x',token_hash='not-hex'}",
    ] {
        let config: Configuration = toml::from_str(&format!(
            "version=1\ndatabase_url_env='MASH_TEST_DATABASE_URL'\nanalytics_database_url_env='MASH_TEST_ANALYTICS_DATABASE_URL'\nnodes=[{node}]\n"
        ))
        .unwrap();
        assert!(identities(&config).is_err(), "{node}");
    }
}

#[test]
fn vector_query_policy_rejects_invalid_or_misplaced_fields() {
    for text in [
        "[query.vector_search]\nalgorithm = 'unknown'",
        "[query.vector_search]\nalgorithm = 'exact'\nef_runtime = 80",
        "[query.vector_search]\nalgorithm = 'hnsw'\nm = 16",
        "[build.vector_search]\nalgorithm = 'hnsw'",
        "[query]\nlimit = 10",
    ] {
        assert!(toml::from_str::<View>(text).is_err(), "accepted {text}");
    }
    for ef in [0, 4097] {
        let views: View = toml::from_str(&format!(
            "[query.vector_search]\nalgorithm = 'hnsw'\nef_runtime = {ef}"
        ))
        .unwrap();
        assert!(views.query.vector_search.validate().is_err());
    }
}
