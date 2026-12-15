//! The reflection's generated response schema.
//! This constrains structure only: Mash still checks citations and coverage.
use schemars::{Schema, SchemaGenerator, generate::SchemaSettings, transform::RecursiveTransform};
use serde_json::{Value, json};

pub(super) fn section(
    kind: mash_app::core::insights::documents::ReportSectionKind,
) -> Result<Schema, crate::AppError> {
    let mut schema = SchemaSettings::draft2020_12()
        .with_transform(RecursiveTransform(strict))
        .into_generator()
        .into_root_schema_for::<super::section::Draft>();
    let kind =
        serde_json::to_value(kind).map_err(|_| crate::AppError::internal("encode section kind"))?;
    let branch = schema
        .get("anyOf")
        .and_then(Value::as_array)
        .and_then(|branches| {
            branches
                .iter()
                .find(|branch| branch["properties"]["kind"]["enum"] == json!([kind]))
        })
        .and_then(Value::as_object)
        .cloned()
        .ok_or_else(|| {
            crate::AppError::usage("This section uses measured facts and does not need a model.")
        })?;
    schema.remove("anyOf");
    for (key, value) in branch {
        schema.insert(key, value);
    }
    Ok(schema)
}

/// Strict output requires every property and forbids invented fields. Nullable
/// fields remain nullable; defaulted lists must be present (and may be empty).
/// Only this generated request schema changes, never the saved-report contract.
fn strict(schema: &mut Schema) {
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

/// Compact area rows mix a chat number with area names. The service checks
/// their order and membership; the schema constrains their length and values.
pub(super) fn area_taggings(generator: &mut SchemaGenerator) -> Schema {
    let area = generator.subschema_for::<mash_app::core::insights::reflection::Area>();
    schemars::json_schema!({
        "type": "array",
        "items": {
            "type": "array", "minItems": 2, "maxItems": 3,
            "items": {"anyOf": [{"type": "integer", "minimum": 1}, area]}
        }
    })
}

#[cfg(test)]
#[path = "schema_tests.rs"]
mod tests;
