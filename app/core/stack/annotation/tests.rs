//! A service in containers annotates as the node asks: its `server.toml`
//! carries the same strict table the native service writes, its private
//! settings the key and the file's revision, and nothing of it is left once
//! the node turns annotation off.
use super::super::files::{SETTINGS, prepare, setting};
use super::super::runtime::Runtime;
use super::super::tests::Fixture;
use super::{Annotating, CONTAINER_KEY, CONTAINER_REVISION};

/// A node that lets the service annotate. Its key's variable is one every
/// test process has, so Mash's configuration finds a key without one being
/// set here.
fn annotating() -> Option<Annotating> {
    let assistant = toml::from_str(
        "base_url = 'https://models.example.com/v1'\ntoken_env = 'HOME'\nmodel = 'example/model'\nannotate = true\n",
    )
    .ok()?;
    Annotating::from_assistant(assistant)
}

#[tokio::test]
async fn a_service_in_containers_is_told_to_annotate_and_given_the_key_by_name() {
    let mut fixture = Fixture::new(&["docker"], "none");
    let version = env!("CARGO_PKG_VERSION");
    prepare(&fixture.host, version, Some(Runtime::Docker))
        .await
        .unwrap();
    let read = |name: &str| std::fs::read_to_string(fixture.host.directory.join(name)).unwrap();
    let plain = read("server.toml");
    assert!(!plain.contains("[annotation]"));
    let settings = read(SETTINGS);
    assert_eq!(setting(&settings, CONTAINER_KEY), None);
    let before = setting(&settings, CONTAINER_REVISION).unwrap().to_owned();

    fixture.host.annotation = annotating;
    prepare(&fixture.host, version, Some(Runtime::Docker))
        .await
        .unwrap();
    let configured: crate::shared::server::configuration::Configuration =
        toml::from_str(&read("server.toml")).unwrap();
    let annotation = configured.annotation.unwrap();
    assert_eq!(annotation.token_env, CONTAINER_KEY);
    assert_eq!(annotation.model, "example/model");
    assert!(annotation.group("personal").is_some());
    let settings = read(SETTINGS);
    let home = std::env::var("HOME").unwrap();
    assert_eq!(setting(&settings, CONTAINER_KEY), Some(home.as_str()));
    assert_ne!(
        setting(&settings, CONTAINER_REVISION),
        Some(before.as_str())
    );
    // The image is never told the key: only the private settings hold it.
    assert!(!read("compose.yaml").contains(&home));

    // Turned off, the table and the key go, and the revision is the plain one.
    fixture.host.annotation = || None;
    prepare(&fixture.host, version, Some(Runtime::Docker))
        .await
        .unwrap();
    assert_eq!(read("server.toml"), plain);
    let settings = read(SETTINGS);
    assert_eq!(setting(&settings, CONTAINER_KEY), None);
    assert_eq!(
        setting(&settings, CONTAINER_REVISION),
        Some(before.as_str())
    );
}

#[tokio::test]
async fn a_service_without_containers_gets_no_container_settings() {
    let mut fixture = Fixture::new(&[], "none");
    fixture.host.annotation = annotating;
    prepare(
        &fixture.host,
        env!("CARGO_PKG_VERSION"),
        Some(Runtime::Native),
    )
    .await
    .unwrap();
    let settings = std::fs::read_to_string(fixture.host.directory.join(SETTINGS)).unwrap();
    assert_eq!(setting(&settings, CONTAINER_KEY), None);
    assert_eq!(setting(&settings, CONTAINER_REVISION), None);
}

/// Background annotation, opted into by the node with its limits, reaches
/// the server alike in containers and without them: the same table, which
/// the server reads back with the node's limits.
#[test]
fn background_annotation_reaches_both_runtimes_with_its_limits() {
    let assistant = toml::from_str(
        "base_url = 'https://models.example.com/v1'\ntoken_env = 'HOME'\nmodel = 'example/model'\nannotate = true\n[background]\ndaily_token_limit = 40000\nmonthly_token_limit = 800000\nidle_minutes = 45\n",
    )
    .unwrap();
    let annotating = Annotating::from_assistant(assistant).unwrap();
    let (server, _) = super::compose_files("version = 1\n", Some(&annotating));
    let native = annotating.native_table();
    for table in [server.trim_start_matches("version = 1\n"), native.as_str()] {
        let configured: toml::Table = table.parse().unwrap();
        let annotation: crate::shared::server::configuration::Annotation =
            configured["annotation"].clone().try_into().unwrap();
        let background = annotation.group("personal").unwrap().background.unwrap();
        assert_eq!(
            (
                background.daily_token_limit,
                background.monthly_token_limit,
                background.idle_minutes
            ),
            (40_000, 800_000, 45)
        );
    }
    // Without it, neither runtime's table has a background table.
    let plain = annotating_without_background();
    assert!(!plain.native_table().contains("background"));
}

fn annotating_without_background() -> Annotating {
    annotating().unwrap()
}
