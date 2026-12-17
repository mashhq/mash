//! The bounded extraction payload and its per-batch response schema.
use super::{Draft, ITEM, Item};
use crate::AppError;
use serde::Serialize;

#[derive(Serialize)]
struct Shown<'a> {
    question: &'a str,
    focus: &'a str,
    max_claims: usize,
    #[serde(skip_serializing_if = "Option::is_none")]
    group: Option<&'a str>,
    items: Vec<ShownItem<'a>>,
}

#[derive(Serialize)]
struct ShownItem<'a> {
    handle: &'a str,
    kind: &'a str,
    source_id: &'a str,
    #[serde(skip_serializing_if = "Option::is_none")]
    chat_id: Option<&'a str>,
    text: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    quote: Option<&'a str>,
}

/// The service schema and local validation use the same per-batch allowance.
pub(super) fn schema(max_claims: usize) -> Result<schemars::Schema, AppError> {
    let mut schema = crate::model::schema::strict_for::<Draft>();
    let claims = schema
        .get_mut("properties")
        .and_then(|properties| properties.get_mut("claims"))
        .and_then(serde_json::Value::as_object_mut)
        .ok_or_else(|| AppError::internal("the extraction schema has no claims array"))?;
    claims.insert("maxItems".into(), max_claims.into());
    Ok(schema)
}

pub(super) fn input(
    question: &str,
    focus: &str,
    group: Option<&str>,
    batch: &[&Item],
    max_claims: usize,
) -> Result<String, AppError> {
    let shown = Shown {
        question,
        focus,
        max_claims,
        group,
        items: batch
            .iter()
            .map(|item| ShownItem {
                handle: &item.handle,
                kind: &item.kind,
                source_id: &item.source_id,
                chat_id: item.chat_id.as_deref(),
                text: super::super::run::clip(&item.text, ITEM),
                quote: item.quote.as_deref(),
            })
            .collect(),
    };
    serde_json::to_string(&shown).map_err(|_| AppError::internal("encode a batch"))
}
