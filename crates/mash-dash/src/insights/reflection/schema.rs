//! The reflection's generated response schema.
//! This constrains structure only: Mash still checks citations and coverage.
use mash_app::model::schema::strict_for;
use schemars::{Schema, SchemaGenerator};
use serde_json::{Value, json};

pub(super) fn section(
    kind: mash_app::core::insights::documents::ReportSectionKind,
) -> Result<Schema, crate::AppError> {
    let mut schema = strict_for::<super::section::Draft>();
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
