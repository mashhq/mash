//! Independent written sections, using the reflection's evidence vocabulary.
use super::{documents, reflection, runtime, types::ProcessRequest};
use crate::{AppError, analytics, config::ResolvedConfig};
pub use mash_protocol::insights::document_sections::{
    Draft, Page, Provenance, RecordRef, Saved, SectionRead, SectionResult, State, WritingStatus,
};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize)]
pub(super) struct Input {
    pub definition: documents::Definition,
    pub period: reflection::Period,
    pub dataset: analytics::Dataset,
    pub memory: Option<reflection::MemoryRows>,
    pub interruptions: Option<Vec<reflection::InterruptedChat>>,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct Write {
    pub prepared: documents::PreparedDocument,
    pub draft: Draft,
    pub model: String,
    pub expected_history_fingerprint: String,
    pub expected_source_revision: String,
    pub expected_memory_fingerprint: Option<String>,
}

pub(super) async fn read(
    configuration: &ResolvedConfig,
    prepared: documents::PreparedDocument,
) -> Result<Page, AppError> {
    let input = reflection::report_input(configuration, &prepared).await?;
    runtime::invoke(
        configuration,
        ProcessRequest::DocumentRead { input },
        120_000,
    )
    .await
}

pub(super) async fn write(
    configuration: &ResolvedConfig,
    request: Write,
) -> Result<SectionResult, AppError> {
    let input = reflection::report_input(configuration, &request.prepared).await?;
    runtime::invoke(
        configuration,
        ProcessRequest::DocumentSection {
            input,
            kind: request.draft.kind(),
            draft: request.draft,
            model: request.model,
            expected_history_fingerprint: request.expected_history_fingerprint,
            expected_source_revision: request.expected_source_revision,
            expected_memory_fingerprint: request.expected_memory_fingerprint,
        },
        120_000,
    )
    .await
}
