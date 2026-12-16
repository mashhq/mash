//! Response schemas for services that decode strictly. A schema constrains
//! structure only: whoever asked still checks what the reply says.
use schemars::{JsonSchema, Schema, generate::SchemaSettings, transform::RecursiveTransform};
use serde_json::{Value, json};

/// The strict draft 2020-12 schema of `T`.
pub fn strict_for<T: JsonSchema>() -> Schema {
    SchemaSettings::draft2020_12()
        .with_transform(RecursiveTransform(strict))
        .into_generator()
        .into_root_schema_for::<T>()
}

/// Strict output requires every property and forbids invented fields. Nullable
/// fields remain nullable; defaulted lists must be present (and may be empty).
/// Only the generated request schema changes, never a saved contract.
pub fn strict(schema: &mut Schema) {
    schema.remove("default");
    if let Some(properties) = schema.get("properties").and_then(Value::as_object) {
        let required = properties.keys().cloned().collect::<Vec<_>>();
        schema.insert("required".into(), json!(required));
        schema.insert("additionalProperties".into(), false.into());
    }
    // Schemars emits oneOf for tagged enums. The kind discriminants make the
    // branches disjoint, so anyOf preserves their meaning in strict APIs.
    if let Some(variants) = schema.remove("oneOf") {
        schema.insert("anyOf".into(), variants);
    }
    if let Some(value) = schema.remove("const") {
        schema.insert("enum".into(), json!([value]));
    }
}
