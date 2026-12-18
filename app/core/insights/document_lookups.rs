//! Model lookups stay within a prepared report and its original evidence.
use super::{analysis, document_sections, documents, runtime, types::ProcessRequest};
use crate::{AppError, config::ResolvedConfig};
pub use mash_protocol::insights::document_sections::{
    Excerpt, Lookup, LookupResult as Result, Speaker,
};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct Request {
    pub prepared: documents::PreparedDocument,
    pub lookup: Lookup,
    pub expected_source_revision: String,
    pub expected_history_fingerprint: String,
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
