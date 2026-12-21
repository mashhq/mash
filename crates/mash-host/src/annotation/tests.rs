//! A service in containers uses the node's assistant as the node asks: its
//! `server.toml` carries the same strict tables the native service writes
//! (the gateway's `[assistant]` always, `[annotation]` when the node opted
//! in), its private settings the key and the file's revision, and nothing of
//! it is left once the node has no assistant.
use super::super::files::{SETTINGS, prepare, setting};
use super::super::runtime::Runtime;
use super::{CONTAINER_KEY, CONTAINER_REVISION, NodeAssistant};
use crate::test_support::Fixture;

/// A node that lets the service annotate. Its key's variable is one every
/// test process has, so Mash's configuration finds a key without one being
/// set here.
fn annotating() -> Option<NodeAssistant> {
    let assistant = toml::from_str(
        "base_url = 'https://models.example.com/v1'\ntoken_env = 'HOME'\nmodel = 'example/model'\nmax_reasoning_tokens = 3000\nannotate = true\n",
    )
    .ok()?;
    Some(NodeAssistant::from_assistant(assistant))
}

/// A node whose assistant the service uses for model requests only.
fn assisting() -> Option<NodeAssistant> {
    let assistant = toml::from_str(
        "base_url = 'https://models.example.com/v1'\ntoken_env = 'HOME'\nmodel = 'example/chat'\nreflection_model = 'example/writer'\nreasoning_effort = 'low'\n",
    )
    .ok()?;
    Some(NodeAssistant::from_assistant(assistant))
}

#[test]
fn node_tool_sets_survive_native_and_compose_configuration() {
    let assistant: crate::config::Assistant = toml::from_str(
        "base_url='https://models.example.com/v1'\ntoken_env='HOME'\nmodel='example/chat'\n\
         [[tool_sets.releases]]\nname='release_status'\ndescription='Read the release manifest.'\n\
         input_schema={type='object',properties={tag={type='string'}}}\n",
    )
    .unwrap();
    assistant.validate().unwrap();
    let expected = assistant.tool_sets.clone();
    let node = NodeAssistant::from_assistant(assistant);
    for generated in [
        node.native_table().unwrap(),
        node.table(CONTAINER_KEY).unwrap(),
    ] {
        let document: toml::Table = toml::from_str(&generated).unwrap();
        let service: mash_protocol::shared::server::configuration::Assistant =
            document["assistant"].clone().try_into().unwrap();
        assert_eq!(*service.group(super::GROUP).unwrap().tool_sets, expected);
    }
}

#[test]
fn decisions_are_configured_for_the_same_group_in_native_and_compose() {
    let mut node = assisting().unwrap();
    node.decisions = Some(toml::from_str(
        "service = 'typesafe'\nmodel = 'fixture/scorer'\ntoken_env = 'MASH_TEST_DECISIONS_KEY'\nmax_prompts_per_month = 123\n",
    ).unwrap());
    for (table, env) in [
        (node.native_table().unwrap(), "MASH_TEST_DECISIONS_KEY"),
        (
            format!(
                "{}{}",
                node.table(CONTAINER_KEY).unwrap(),
                node.decisions_table(Some(super::CONTAINER_DECISIONS_KEY))
            ),
            super::CONTAINER_DECISIONS_KEY,
        ),
    ] {
        let value: toml::Value = toml::from_str(&table).unwrap();
        let decisions = &value["assistant"]["groups"]["personal"]["decisions"];
        assert_eq!(decisions["model"].as_str(), Some("fixture/scorer"));
        assert_eq!(decisions["token_env"].as_str(), Some(env));
        assert_eq!(decisions["max_prompts_per_month"].as_integer(), Some(123));
    }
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
    let gateway = configured.assistant.unwrap();
    assert_eq!(gateway.token_env, CONTAINER_KEY);
    assert_eq!(gateway.model, "example/model");
    // The node's reasoning budget holds for Mashy; annotation reasons not
    // at all unless the node asks for it.
    assert_eq!(gateway.max_reasoning_tokens, Some(3_000));
    assert_eq!(annotation.max_reasoning_tokens, None);
    assert_eq!(
        annotation.reasoning_effort,
        Some(crate::config::ReasoningEffort::None)
    );
    assert!(gateway.group("personal").is_some());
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
    let annotating = NodeAssistant::from_assistant(assistant);
    let (server, _) = super::compose_files("version = 1\n", Some(&annotating)).unwrap();
    let native = annotating.native_table().unwrap();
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
    assert!(!plain.native_table().unwrap().contains("background"));
}

fn annotating_without_background() -> NodeAssistant {
    annotating().unwrap()
}

/// A node with an assistant but no opt-in to annotation: the service in
/// containers gets the gateway's table and the key, and no `[annotation]`.
#[tokio::test]
async fn a_service_in_containers_makes_the_nodes_model_requests_with_the_key_by_name() {
    let mut fixture = Fixture::new(&["docker"], "none");
    fixture.host.annotation = assisting;
    let version = env!("CARGO_PKG_VERSION");
    prepare(&fixture.host, version, Some(Runtime::Docker))
        .await
        .unwrap();
    let read = |name: &str| std::fs::read_to_string(fixture.host.directory.join(name)).unwrap();
    let configured: crate::shared::server::configuration::Configuration =
        toml::from_str(&read("server.toml")).unwrap();
    assert!(configured.annotation.is_none());
    let gateway = configured.assistant.unwrap();
    assert_eq!(gateway.base_url, "https://models.example.com/v1");
    assert_eq!(gateway.token_env, CONTAINER_KEY);
    assert_eq!(gateway.model, "example/chat");
    assert_eq!(gateway.reflection_model(), "example/writer");
    assert_eq!(gateway.reflection_max_tokens, 24_000);
    assert_eq!(
        gateway.reasoning_effort,
        Some(crate::config::ReasoningEffort::Low)
    );
    let limits = gateway.group("personal").unwrap();
    assert!(limits.monthly_token_limit.is_none() && limits.monthly_cost_limit_usd.is_none());
    let home = std::env::var("HOME").unwrap();
    assert_eq!(setting(&read(SETTINGS), CONTAINER_KEY), Some(home.as_str()));
    assert!(!read("compose.yaml").contains(&home));
}

/// Mashy's reasoning effort stays Mashy's: annotation is off unless
/// `annotation_reasoning_effort` asks for some.
#[test]
fn annotation_reasons_only_when_the_node_asks_for_it() {
    use crate::config::ReasoningEffort::{Low, Medium, None as Off};
    let read = |extra: &str| {
        let assistant = toml::from_str(&format!(
            "base_url = 'https://models.example.com/v1'\ntoken_env = 'HOME'\nmodel = 'example/model'\nreasoning_effort = 'low'\nannotate = true\n{extra}"
        ))
        .unwrap();
        let configured: toml::Table = NodeAssistant::from_assistant(assistant)
            .native_table()
            .unwrap()
            .parse()
            .unwrap();
        let annotation: crate::shared::server::configuration::Annotation =
            configured["annotation"].clone().try_into().unwrap();
        let gateway: crate::shared::server::configuration::Assistant =
            configured["assistant"].clone().try_into().unwrap();
        (annotation.reasoning().effort, gateway.reasoning_effort)
    };
    assert_eq!(read(""), (Some(Off), Some(Low)));
    assert_eq!(
        read("annotation_reasoning_effort = 'medium'\n"),
        (Some(Medium), Some(Low))
    );
}
