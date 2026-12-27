//! Fixed lookups, each a constant parameterized query
//! over the analytical views, run through the service's validated SQL path
//! with its restricted login, within the question's scope. Words become
//! bound `LIKE` patterns; lookup arguments never become SQL text.
use super::types::{Figure, Item};
use crate::analytics::{FieldCoverage, Limits, Query, QueryScope, ResultSet, Scalar};
use std::collections::BTreeMap;

/// How long one lookup may take, in milliseconds.
const TIMEOUT_MS: u32 = 30_000;

/// What one lookup found.
#[derive(Debug, Clone, Default, serde::Serialize, serde::Deserialize, schemars::JsonSchema)]
pub struct Found {
    pub items: Vec<Item>,
    pub figures: Vec<Figure>,
    pub truncated: bool,
    pub coverage: Vec<FieldCoverage>,
    pub revision: Option<String>,
}

pub(crate) fn query_of(
    nodes: Option<Vec<String>>,
    sql: String,
    parameters: BTreeMap<String, Scalar>,
    selection: Option<QueryScope>,
    max_rows: u32,
) -> Query {
    Query {
        nodes,
        selection,
        sql,
        parameters,
        limits: Limits {
            max_rows,
            max_bytes: 4_000_000,
            timeout_ms: TIMEOUT_MS,
        },
    }
}

pub(crate) fn found(result: &ResultSet) -> Found {
    Found {
        truncated: result.truncated,
        coverage: result.provenance.coverage.clone(),
        revision: Some(result.provenance.source_revision.clone()),
        ..Found::default()
    }
}

pub(crate) fn blank() -> Item {
    Item {
        handle: String::new(),
        kind: String::new(),
        value: None,
        text: String::new(),
        quote: None,
        source_id: String::new(),
        node: None,
        chat_id: None,
        message_id: None,
        record_id: None,
        at: None,
        state: None,
    }
}

pub(crate) fn column(result: &ResultSet, name: &str) -> Option<usize> {
    result.columns.iter().position(|column| column.name == name)
}

pub(crate) fn text(result: &ResultSet, row: &[Scalar], name: &str) -> Option<String> {
    match row.get(column(result, name)?)? {
        Scalar::Text(text) => Some(text.clone()).filter(|text| !text.is_empty()),
        Scalar::Integer(value) => Some(value.to_string()),
        Scalar::Number(value) => Some(value.to_string()),
        Scalar::Boolean(value) => Some(value.to_string()),
        Scalar::Null => None,
    }
}

pub(crate) fn number(result: &ResultSet, row: &[Scalar], name: &str) -> Option<f64> {
    scalar_number(row.get(column(result, name)?)?)
}

pub(crate) fn scalar_number(value: &Scalar) -> Option<f64> {
    match value {
        #[expect(clippy::cast_precision_loss, reason = "a figure shown to a reader")]
        Scalar::Integer(value) => Some(*value as f64),
        Scalar::Number(value) if value.is_finite() => Some(*value),
        Scalar::Text(text) => text.parse::<f64>().ok().filter(|value| value.is_finite()),
        _ => None,
    }
}
