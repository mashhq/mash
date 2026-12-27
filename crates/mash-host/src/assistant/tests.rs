//! A service in containers uses the node's assistant as the node asks: its
//! `server.toml` carries the same strict table the native service writes
//! (the gateway's `[assistant]`), its private settings the key and the
//! file's revision, and nothing of it is left once the node has no
//! assistant.
use super::super::files::{SETTINGS, prepare, setting};
use super::super::runtime::Runtime;
use super::{CONTAINER_KEY, CONTAINER_REVISION, NodeAssistant};
use crate::test_support::Fixture;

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
async fn a_service_without_containers_gets_no_container_settings() {
    let mut fixture = Fixture::new(&[], "none");
    fixture.host.assistant = assisting;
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

/// A node with an assistant but no opt-in to annotation: the service in
/// containers gets the gateway's table and the key, and no `[annotation]`.
#[tokio::test]
async fn a_service_in_containers_makes_the_nodes_model_requests_with_the_key_by_name() {
    let mut fixture = Fixture::new(&["docker"], "none");
    fixture.host.assistant = assisting;
    let version = env!("CARGO_PKG_VERSION");
    prepare(&fixture.host, version, Some(Runtime::Docker))
        .await
        .unwrap();
    let read = |name: &str| std::fs::read_to_string(fixture.host.directory.join(name)).unwrap();
    let configured: crate::shared::server::configuration::Configuration =
        toml::from_str(&read("server.toml")).unwrap();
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
