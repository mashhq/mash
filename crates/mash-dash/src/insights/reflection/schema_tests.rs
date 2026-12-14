use super::Request;
use crate::{assistant::Completion, config::Assistant};
use mash_app::core::insights::documents::ReportSectionKind as Kind;
use mash_app::core::insights::reflection::Action;
use serde_json::{Value, json};

#[test]
fn each_written_section_has_one_strict_root_object() {
    use mash_app::core::insights::documents::ReportSectionKind as Kind;
    let assistant: Assistant = serde_json::from_value(json!({
        "base_url":"http://localhost/v1", "token_env":"KEY", "model":"fixture/model"
    }))
    .unwrap();
    for kind in [
        Kind::Summary,
        Kind::Topics,
        Kind::Priorities,
        Kind::Observations,
        Kind::Projects,
        Kind::Friction,
        Kind::Automations,
        Kind::Questions,
        Kind::TimePattern,
    ] {
        let request = Request::section(
            &assistant,
            Completion {
                model: &assistant.model,
                messages: &[],
                tools: &[],
                tool_choice: "none",
                stream: false,
                max_tokens: 2000,
                reasoning_effort: None,
            },
            kind,
        )
        .unwrap();
        let value = serde_json::to_value(request).unwrap();
        let schema = &value["response_format"]["json_schema"]["schema"];
        assert_eq!(schema["type"], "object", "{kind:?}");
        assert_eq!(schema["additionalProperties"], false);
        assert!(schema.get("anyOf").is_none());
        assert_eq!(schema["properties"]["kind"]["enum"], json!([kind]));
        let properties = schema["properties"].as_object().unwrap();
        assert_eq!(
            schema["required"].as_array().unwrap().len(),
            properties.len()
        );
        assert!(!properties.contains_key("source_revision"));
    }
    assert!(
        Request::section(
            &assistant,
            Completion {
                model: &assistant.model,
                messages: &[],
                tools: &[],
                tool_choice: "none",
                stream: false,
                max_tokens: 2000,
                reasoning_effort: None,
            },
            Kind::Numbers
        )
        .is_err()
    );
}

fn request(base_url: &str, kind: Kind) -> Value {
    let assistant: Assistant = serde_json::from_value(json!({
        "base_url": base_url, "token_env": "KEY", "model": "fixture/model"
    }))
    .unwrap();
    serde_json::to_value(
        Request::section(
            &assistant,
            Completion {
                model: &assistant.model,
                messages: &[],
                tools: &[],
                tool_choice: "auto",
                stream: false,
                max_tokens: 100_000,
                reasoning_effort: None,
            },
            kind,
        )
        .unwrap(),
    )
    .unwrap()
}

#[test]
fn only_openrouter_receives_capability_routing_and_every_service_receives_the_schema() {
    for (url, routed) in [
        ("https://openrouter.ai/api/v1", true),
        ("https://OPENROUTER.AI/api/v1/", true),
        ("https://openrouter.ai.example.com/v1", false),
        ("https://example.com/openrouter.ai", false),
        ("http://127.0.0.1:1234/v1", false),
    ] {
        let value = request(url, Kind::Friction);
        assert_eq!(value.get("provider").is_some(), routed);
        if routed {
            assert_eq!(value["provider"], json!({"require_parameters": true}));
        }
        assert_eq!(value["response_format"]["type"], "json_schema");
        assert_eq!(value["response_format"]["json_schema"]["strict"], true);
        assert_eq!(
            value["response_format"]["json_schema"]["schema"]["type"],
            "object"
        );
    }
}

#[test]
fn action_schema_requires_path_and_diff_and_forbids_the_failed_rule_shape() {
    let schema =
        request("http://localhost/v1", Kind::Friction)["response_format"]["json_schema"]["schema"]
            .clone();
    let variants = schema["$defs"]["Action"]["anyOf"].as_array().unwrap();
    let action = variants
        .iter()
        .find(|variant| variant["properties"]["kind"]["enum"] == json!(["agents_md"]))
        .unwrap();
    assert_eq!(action["required"], json!(["diff", "kind", "path"]));
    assert_eq!(action["additionalProperties"], false);
    assert!(action["properties"].get("rule").is_none());
    // The schema points to the same enum that actually reads the report.
    assert_eq!(
        schema["$defs"]["Fix"]["properties"]["actions"]["items"]["$ref"],
        "#/$defs/Action"
    );
    assert!(
        serde_json::from_value::<Action>(
            json!({"kind":"agents_md", "path":"AGENTS.md", "diff":"@@ -1 +1 @@\n-old\n+new"})
        )
        .is_ok()
    );
    assert!(
        serde_json::from_value::<Action>(json!({"kind":"agents_md", "rule":"a rule"})).is_err()
    );
}

#[test]
fn generated_schema_closes_every_object_and_keeps_nullable_fields_and_limits() {
    fn check(value: &Value) {
        match value {
            Value::Object(object) => {
                assert!(!object.contains_key("default"));
                assert!(!object.contains_key("oneOf"));
                if let Some(properties) = object.get("properties").and_then(Value::as_object) {
                    assert_eq!(object["additionalProperties"], false);
                    assert_eq!(
                        object["required"],
                        json!(properties.keys().collect::<Vec<_>>())
                    );
                }
                for child in object.values() {
                    check(child);
                }
            }
            Value::Array(values) => {
                for child in values {
                    check(child);
                }
            }
            _ => {}
        }
    }
    let schema =
        request("http://localhost/v1", Kind::Friction)["response_format"]["json_schema"]["schema"]
            .clone();
    check(&schema);
    let summary = request("http://localhost/v1", Kind::Summary);
    assert_eq!(
        summary["response_format"]["json_schema"]["schema"]["properties"]["summary"]["maxLength"],
        400
    );
    let schema = request("http://localhost/v1", Kind::TimePattern)["response_format"]["json_schema"]["schema"].clone();
    check(&schema);
    assert_eq!(
        schema["properties"]["time_pattern"]["type"],
        json!(["string", "null"])
    );
    let schema = request("http://localhost/v1", Kind::Priorities)["response_format"]["json_schema"]
        ["schema"]
        .clone();
    check(&schema);
    assert_eq!(schema["properties"]["areas"]["items"]["maxItems"], 3);
    assert_eq!(
        schema["properties"]["areas"]["items"]["items"]["anyOf"][1]["$ref"],
        "#/$defs/Area"
    );
}
