use super::super::text;
use serde_json::Value;

#[derive(serde::Deserialize)]
struct Fixture {
    name: String,
    text: String,
    secrets: Vec<String>,
}

fn fixtures() -> Vec<Fixture> {
    [
        include_str!("../fixtures/fixtures.json"),
        include_str!("../fixtures/additional.json"),
        include_str!("../fixtures/audit-regressions.json"),
    ]
    .into_iter()
    .flat_map(|file| serde_json::from_str::<Vec<Fixture>>(file).unwrap())
    .collect()
}

/// A Codex command item as Codex's own serializer writes it: the type tag
/// first, then the payload's typed fields, then its retained context.
fn command_item(text: &str) -> String {
    let text = serde_json::to_string(text).unwrap();
    format!(
        r#"{{"type":"commandExecution","durationMs":12,"status":"completed","aggregatedOutput":{text},"command":{text},"exitCode":0,"id":"call-1"}}"#
    )
}

/// Every string replaced by an empty one: keys, nesting, numbers and literals.
fn shape(value: &Value) -> Value {
    match value {
        Value::String(_) => Value::String(String::new()),
        Value::Array(items) => Value::Array(items.iter().map(shape).collect()),
        Value::Object(fields) => Value::Object(
            fields
                .iter()
                .map(|(key, value)| (key.clone(), shape(value)))
                .collect(),
        ),
        other => other.clone(),
    }
}

fn strings(value: &Value, found: &mut Vec<String>) {
    match value {
        Value::String(text) => found.push(text.clone()),
        Value::Array(items) => items.iter().for_each(|item| strings(item, found)),
        Value::Object(fields) => fields.values().for_each(|item| strings(item, found)),
        Value::Null | Value::Bool(_) | Value::Number(_) => {}
    }
}

/// Masks `document` and checks what every serialized tool item must keep:
/// valid JSON of the same shape, no secret in any value, idempotence.
fn masked(name: &str, document: &str, secrets: &[String]) -> Value {
    let safe = text(document);
    assert_eq!(text(&safe), safe, "idempotence: {name}");
    let value: Value =
        serde_json::from_str(&safe).unwrap_or_else(|_| panic!("masking broke the JSON: {name}"));
    assert_eq!(
        shape(&value),
        shape(&serde_json::from_str(document).unwrap()),
        "masking changed the shape: {name}"
    );
    let mut found = Vec::new();
    strings(&value, &mut found);
    let joined = found.join("\n");
    for secret in secrets {
        assert!(
            !joined.contains(secret.as_str()),
            "missed credential: {name}"
        );
        assert!(!safe.contains(secret.as_str()), "missed credential: {name}");
    }
    value
}

#[test]
fn credentials_in_serialized_tool_items_are_masked_inside_their_strings() {
    for fixture in fixtures() {
        let name = &fixture.name;
        let item = masked(name, &command_item(&fixture.text), &fixture.secrets);
        assert_eq!(item["type"], "commandExecution", "{name}");
        assert_eq!(item["status"], "completed", "{name}");
        assert_eq!(item["durationMs"], 12, "{name}");
        assert_eq!(item["exitCode"], 0, "{name}");
        // A credential split over several strings is masked in each of them.
        let lines: Vec<&str> = fixture.text.split('\n').collect();
        let document = serde_json::json!({"type": "fileChange", "lines": lines}).to_string();
        masked(name, &document, &fixture.secrets);
        let nested =
            serde_json::json!({"arguments": {"input": fixture.text}, "type": "mcpToolCall"});
        masked(name, &nested.to_string(), &fixture.secrets);
        // JSON inside a JSON string keeps the outer document valid.
        let encoded =
            serde_json::json!({"arguments": nested.to_string(), "type": "dynamicToolCall"});
        masked(name, &encoded.to_string(), &fixture.secrets);
    }
}

#[test]
fn a_credential_never_eats_the_quote_or_escape_after_it() {
    for (command, secret) in [
        // An unquoted value runs up to the backslash of an escaped quote.
        ("curl -d \"token=s3cr3tv4lue\" next", "s3cr3tv4lue"),
        (
            "curl -H \"Authorization: Bearer s3cr3tv4lue\" next",
            "s3cr3tv4lue",
        ),
        // An unterminated quoted value runs to the end of the text.
        ("export password=\"s3cr3tv4lue", "s3cr3tv4lue"),
        (
            "cat key.pem\n-----BEGIN PRIVATE KEY-----\nMIIEvs3cr3tv4lue",
            "MIIEvs3cr3tv4lue",
        ),
        // Quoted values and URL credentials beside escaped quotes.
        ("echo password='s3cr3tv4lue' \"next\"", "s3cr3tv4lue"),
        (
            "git clone https://me:s3cr3tv4lue@example.com/x \"next\"",
            "s3cr3tv4lue",
        ),
    ] {
        let item = masked(command, &command_item(command), &[secret.to_owned()]);
        assert_eq!(item["type"], "commandExecution", "{command}");
        assert_eq!(item["status"], "completed", "{command}");
        assert_eq!(item["exitCode"], 0, "{command}");
    }
}

#[test]
fn keys_are_masked_only_by_a_credential_inside_them() {
    assert_eq!(
        text(r#"{"token=s3cr3tv4lue":1,"type":"commandExecution"}"#),
        r#"{"token=[REDACTED_SECRET]":1,"type":"commandExecution"}"#
    );
    assert_eq!(
        text(r#"{"password":"hunter2","type":"commandExecution"}"#),
        r#"{"password":"[REDACTED_SECRET]","type":"commandExecution"}"#
    );
}

#[test]
fn text_that_is_not_one_json_document_keeps_the_plain_replacement() {
    for plain in [
        r#"password="hunter2" and {"a":1}"#,
        r#"{"password":"hunter2""#,
        r#""password=hunter2""#,
    ] {
        let safe = text(plain);
        assert!(!safe.contains("hunter2"), "{plain}");
        assert!(safe.contains("[REDACTED_SECRET]"), "{plain}");
    }
}

#[test]
fn an_oversized_document_masks_every_value_and_keeps_its_keys() {
    let large = "x".repeat(2 * 1024 * 1024);
    let document = serde_json::json!({"output": large, "exitCode": 3, "type": "commandExecution"});
    let value: Value = serde_json::from_str(&text(&document.to_string())).unwrap();
    assert_eq!(
        value,
        serde_json::json!({"output": "[REDACTED_SECRET]", "exitCode": 3, "type": "[REDACTED_SECRET]"})
    );
}
