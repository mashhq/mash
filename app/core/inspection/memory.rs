//! Saved memory for the project `status` was asked from: how much of the
//! session-start index's budget its records use.
use crate::config::SharedConfig;
use crate::records::{Scope, recall};
use serde::Serialize;
use std::path::Path;

#[derive(Debug, Serialize, schemars::JsonSchema)]
pub struct ProjectMemory {
    /// The project whose records were counted.
    pub(in crate::core) scope: Scope,
    /// Established records in force for the project and the person.
    pub(in crate::core) records: usize,
    /// Records the index never lists: unconfirmed, resting on changed
    /// evidence or in conflict. Review them with `/mash:review-memory`.
    pub(in crate::core) needs_review: usize,
    /// Bytes of the index a session starts with.
    pub(in crate::core) index_bytes: usize,
    pub(in crate::core) index_budget: usize,
    /// Records the budget leaves to `recall_records`.
    pub(in crate::core) index_omitted: usize,
}

/// The index for the checkout holding `directory`, read once from the
/// service; none outside a Git checkout.
pub(super) async fn memory(
    server: &SharedConfig,
    directory: &Path,
) -> (Option<ProjectMemory>, Option<String>) {
    let Some(checkout) = mash_model::platform::checkout::of(directory).await else {
        return (None, None);
    };
    let scope = match checkout.origin {
        Some(identity) => Scope::Repository { identity },
        None => Scope::LocalProject {
            path: checkout.toplevel,
        },
    };
    let request = recall::Request {
        scope: scope.clone(),
        query: None,
        file: None,
        include_personal: true,
        include_review: false,
        limit: None,
        byte_budget: None,
        machines: recall::Machines::Group,
        format: recall::Format::Index,
    };
    match crate::shared::client::records::recall(server, &request).await {
        Ok(recall::Response {
            index: Some(index), ..
        }) => (
            Some(ProjectMemory {
                scope,
                records: index.lines.len() + index.omitted,
                needs_review: index.needs_review,
                index_bytes: index.bytes,
                index_budget: index.budget,
                index_omitted: index.omitted,
            }),
            None,
        ),
        Ok(_) => (None, Some("the service returned no memory index".into())),
        Err(error) => (None, Some(error.error.message)),
    }
}
