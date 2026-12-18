//! Descriptive legacy chart provenance, never a canonical query or write scope.
pub(super) mod controls;
use super::dates;
pub(in crate::insights) mod numbers;
pub(super) mod objects;
mod options;
pub(in crate::insights) mod selection;
#[cfg(test)]
mod tests;

use mash_protocol::{analytics::FieldCoverage, insights::analysis};
use serde::{Deserialize, Deserializer, Serialize, de::Error};
use serde_json::value::RawValue;
use std::collections::BTreeMap;

#[derive(Serialize)]
#[serde(untagged)]
pub(super) enum Provenance {
    Query(Box<Query>),
    Analysis(Box<Analysis>),
}

#[derive(Deserialize)]
struct Kind {
    operation: Option<String>,
}

impl<'de> Deserialize<'de> for Provenance {
    fn deserialize<D: Deserializer<'de>>(decoder: D) -> Result<Self, D::Error> {
        // Untagged buffering would erase integer spelling before the private
        // numeric leaves can check it. Parse the selected record directly.
        let raw = Box::<RawValue>::deserialize(decoder)?;
        if !raw.get().starts_with('{') {
            return Err(D::Error::custom("provenance must be an object"));
        }
        let kind: Kind = serde_json::from_str(raw.get()).map_err(D::Error::custom)?;
        if kind.operation.is_some() {
            serde_json::from_str(raw.get())
                .map(|value| Self::Analysis(Box::new(value)))
                .map_err(D::Error::custom)
        } else {
            serde_json::from_str(raw.get())
                .map(|value| Self::Query(Box::new(value)))
                .map_err(D::Error::custom)
        }
    }
}

impl Provenance {
    pub(super) fn validate(&self) -> Result<(), ()> {
        match self {
            Self::Query(value) => value
                .scope
                .as_ref()
                .map_or(Ok(()), selection::Scope::validate),
            Self::Analysis(value) => {
                value
                    .scope
                    .as_ref()
                    .map_or(Ok(()), selection::Scope::validate)?;
                value.request.validate()?;
                controls::presentation(&value.presentation)
            }
        }
    }
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Query {
    source_revision: String,
    #[serde(deserialize_with = "objects::many")]
    sources: Vec<selection::Source>,
    sql: String,
    parameters: BTreeMap<String, numbers::Scalar>,
    executed_at: String,
    #[serde(default, deserialize_with = "objects::optional")]
    scope: Option<selection::Scope>,
    #[serde(default)]
    excluded_undated_messages: u64,
    #[serde(default, deserialize_with = "objects::many")]
    coverage: Vec<FieldCoverage>,
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Analysis {
    operation: analysis::Operation,
    source_revision: String,
    #[serde(deserialize_with = "objects::many")]
    sources: Vec<selection::Source>,
    #[serde(default, deserialize_with = "objects::optional")]
    scope: Option<selection::Scope>,
    #[serde(default)]
    excluded_undated_messages: u64,
    #[serde(default)]
    excluded_automated_messages: u64,
    executed_at: String,
    run_id: String,
    #[serde(deserialize_with = "objects::one")]
    request: options::Options,
    input_fingerprint: String,
    algorithm: String,
    software: BTreeMap<String, String>,
    #[serde(default = "recipe")]
    recipe: String,
    embedding_recipe: Option<String>,
    embedding_model: Option<String>,
    #[serde(default = "cpu")]
    device: String,
    #[serde(default = "precision")]
    precision: String,
    #[serde(default, deserialize_with = "controls::presentation_input")]
    presentation: analysis::AnalysisPresentation,
    #[serde(default, deserialize_with = "objects::many")]
    topic_merges: Vec<analysis::TopicMerge>,
}

fn recipe() -> String {
    "canonical-dialogue-v1;ordered-messages;no-tool-content".into()
}
fn cpu() -> String {
    "cpu".into()
}
fn precision() -> String {
    "float64".into()
}
