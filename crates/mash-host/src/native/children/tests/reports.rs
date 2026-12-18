use super::*;

#[test]
fn saved_reports_keep_the_same_root_without_the_python_runtime() {
    let layout = Layout::new(Path::new("/home/ada/.mash/service"));
    let config: toml::Table = server_config(&layout, SETTINGS, false, &Search::Words, None)
        .unwrap()
        .parse()
        .unwrap();
    assert!(!config.contains_key("insights_url_env"));
    assert!(!config.contains_key("insights_token_env"));
    assert_eq!(
        config["insights_reports_dir"].as_str(),
        layout.insights_data().join("reports").to_str()
    );
    assert!(service("mash").contains(&"      - insights:/var/lib/mash-insights"));
    assert!(service("insights").contains(&"      - insights:/var/lib/mash-insights"));
    assert!(INSIGHTS_IMAGE.contains("useradd --uid 10001"));
    assert!(
        include_str!("../../../../../../deployment/compose/Dockerfile")
            .contains("useradd --uid 10001")
    );
}
