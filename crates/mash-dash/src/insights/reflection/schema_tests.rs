use super::section;
use mash_app::core::insights::documents::ReportSectionKind as Kind;
use mash_app::core::insights::reflection::Action;
use serde_json::{Value, json};

#[test]
fn each_written_section_has_one_strict_root_object() {
    use mash_app::core::insights::documents::ReportSectionKind as Kind;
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
        let schema = serde_json::to_value(section(kind).unwrap()).unwrap();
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
    assert!(section(Kind::Numbers).is_err());
}

fn schema(kind: Kind) -> Value {
    serde_json::to_value(section(kind).unwrap()).unwrap()
}

#[test]
fn action_schema_requires_path_and_diff_and_forbids_the_failed_rule_shape() {
    let schema = schema(Kind::Friction);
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
    let friction = schema(Kind::Friction);
    check(&friction);
    let summary = schema(Kind::Summary);
    assert_eq!(summary["properties"]["summary"]["maxLength"], 400);
    let time = schema(Kind::TimePattern);
    check(&time);
    assert_eq!(
        time["properties"]["time_pattern"]["type"],
        json!(["string", "null"])
    );
    let schema = schema(Kind::Priorities);
    check(&schema);
    assert_eq!(schema["properties"]["areas"]["items"]["maxItems"], 3);
    assert_eq!(
        schema["properties"]["areas"]["items"]["items"]["anyOf"][1]["$ref"],
        "#/$defs/Area"
    );
}
