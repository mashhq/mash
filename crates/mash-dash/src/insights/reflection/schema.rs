//! The reflection's generated response schema and `OpenRouter` capability routing.
//! This constrains structure only: Mash still checks citations and coverage.
use super::model::Draft;
use crate::{assistant::Completion, config::Assistant};
use schemars::{Schema, SchemaGenerator, generate::SchemaSettings, transform::RecursiveTransform};
use serde::Serialize;
use serde_json::{Value, json};
use std::sync::LazyLock;

static DRAFT: LazyLock<Schema> = LazyLock::new(|| {
    SchemaSettings::draft2020_12()
        .with_transform(RecursiveTransform(strict))
        .into_generator()
        .into_root_schema_for::<Draft>()
});

/// A reflection alone requests a schema; ordinary chat requests are unchanged.
#[derive(Serialize)]
pub(super) struct Request<'a> {
    #[serde(flatten)]
    completion: Completion<'a>,
    response_format: ResponseFormat,
    #[serde(skip_serializing_if = "Option::is_none")]
    provider: Option<Provider>,
}

#[derive(Serialize)]
#[serde(tag = "type", rename_all = "snake_case")]
enum ResponseFormat {
    JsonSchema { json_schema: OutputSchema },
}

#[derive(Serialize)]
struct OutputSchema {
    name: &'static str,
    strict: bool,
    schema: Schema,
}

#[derive(Serialize)]
struct Provider {
    require_parameters: bool,
}

impl<'a> Request<'a> {
    pub(super) fn new(assistant: &Assistant, completion: Completion<'a>) -> Self {
        Self::with_schema(assistant, completion, DRAFT.clone())
    }

    pub(super) fn section(
        assistant: &Assistant,
        completion: Completion<'a>,
        kind: mash_app::core::insights::documents::ReportSectionKind,
    ) -> Result<Self, crate::AppError> {
        let mut schema = SchemaSettings::draft2020_12()
            .with_transform(RecursiveTransform(strict))
            .into_generator()
            .into_root_schema_for::<super::section::Draft>();
        let kind = serde_json::to_value(kind)
            .map_err(|_| crate::AppError::internal("encode section kind"))?;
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
                crate::AppError::usage(
                    "This section uses measured facts and does not need a model.",
                )
            })?;
        schema.remove("anyOf");
        for (key, value) in branch {
            schema.insert(key, value);
        }
        Ok(Self::with_schema(assistant, completion, schema))
    }

    fn with_schema(assistant: &Assistant, completion: Completion<'a>, schema: Schema) -> Self {
        // This preference belongs to OpenRouter, not the OpenAI-compatible wire
        // format. Match the parsed host, never a substring or a model name.
        let openrouter = reqwest::Url::parse(&assistant.base_url)
            .is_ok_and(|url| url.host_str() == Some("openrouter.ai"));
        Self {
            completion,
            response_format: ResponseFormat::JsonSchema {
                json_schema: OutputSchema {
                    name: "reflection",
                    strict: true,
                    schema,
                },
            },
            provider: openrouter.then_some(Provider {
                require_parameters: true,
            }),
        }
    }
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
