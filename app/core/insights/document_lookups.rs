//! Model lookups stay within a prepared report and its original evidence.
use super::{analysis, document_sections, documents, runtime, types::ProcessRequest};
use crate::{AppError, config::ResolvedConfig};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Deserialize, Serialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum Lookup {
    ReadChat {
        source_id: String,
        chat_id: String,
        message_id: Option<String>,
    },
    /// Literal case-insensitive phrase search, not semantic search.
    Search { query: String, by: Option<Speaker> },
}

#[derive(Debug, Clone, Copy, Deserialize, Serialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Speaker {
    Reader,
    Agent,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct Request {
    pub prepared: documents::PreparedDocument,
    pub lookup: Lookup,
    pub expected_source_revision: String,
    pub expected_history_fingerprint: String,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Excerpt {
    pub source_id: String,
    pub chat_id: String,
    pub message_id: String,
    pub role: crate::role::Role,
    pub text: String,
    pub clipped: bool,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Result {
    pub messages: Vec<Excerpt>,
    pub more: bool,
}

pub(super) async fn run(
    configuration: &ResolvedConfig,
    request: Request,
) -> std::result::Result<Result, AppError> {
    let definition = request.prepared.report.definition;
    let period = request.prepared.period;
    definition.scope.validate()?;
    let options = analysis::Options {
        selection: definition.scope.selection(&period),
        ..analysis::Options::reflection()
    };
    let selection = analysis::selection(&options)?;
    let dataset = super::source(
        configuration,
        definition.scope.nodes.clone(),
        Some(selection),
    )
    .await?;
    runtime::invoke(
        configuration,
        ProcessRequest::DocumentLookup {
            input: document_sections::Input {
                definition,
                period,
                dataset,
                memory: None,
                interruptions: None,
            },
            lookup: request.lookup,
            expected_source_revision: request.expected_source_revision,
            expected_history_fingerprint: request.expected_history_fingerprint,
        },
        120_000,
    )
    .await
}
