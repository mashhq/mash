use super::*;

#[test]
fn the_server_configuration_is_the_compose_stacks_with_its_own_address_and_data() {
    let layout = Layout::new(Path::new("/home/ada/.mash/service"));
    let config: toml::Table =
        children::server_config(&layout, SETTINGS_TEXT, false, &Search::Words, None)
            .unwrap()
            .parse()
            .unwrap();
    assert_eq!(config["listen"].as_str(), Some("127.0.0.1:8787"));
    assert_eq!(
        config["data_dir"].as_str(),
        Some("/home/ada/.mash/service/native/data/server")
    );
    assert_eq!(
        config["insights_reports_dir"].as_str(),
        layout.insights_data().join("reports").to_str()
    );
    assert!(!config.contains_key("insights_url_env"));
    // The rest is the Compose stack's own server.toml.
    let mut compose: toml::Table = include_str!("../../../../../deployment/compose/server.toml")
        .parse()
        .unwrap();
    let mut ours = config.clone();
    for key in [
        "listen",
        "data_dir",
        "insights_url_env",
        "insights_reports_dir",
    ] {
        compose.remove(key);
        ours.remove(key);
    }
    assert_eq!(ours, compose);

    let missing = SETTINGS_TEXT.replace("MASH_QDRANT_PORT=6999\n", "");
    let error = children::plan(
        &layout,
        &missing,
        Path::new("x"),
        None,
        &Search::Words,
        &[],
        "1",
    )
    .err()
    .unwrap();
    assert!(error.error.message.contains("holds no MASH_QDRANT_PORT"));
    let named = SETTINGS_TEXT.replace("=127.0.0.1", "=localhost");
    let error = children::server_config(&layout, &named, false, &Search::Words, None).unwrap_err();
    assert!(error.error.message.contains("must be an IP address"));
}
