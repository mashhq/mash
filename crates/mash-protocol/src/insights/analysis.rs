//! Portable analysis wire models and pure input validation.
#[path = "analysis_controls.rs"]
mod controls;
#[path = "analysis_data.rs"]
mod data;
#[path = "analysis_embeddings.rs"]
mod embeddings;
#[path = "analysis_metadata.rs"]
mod metadata;
#[path = "analysis_presentation.rs"]
mod presentation;
#[path = "analysis_request.rs"]
mod request;
#[cfg(test)]
#[path = "analysis_tests.rs"]
mod tests;
#[path = "analysis_timeline.rs"]
mod timeline;
#[path = "analysis_validation.rs"]
pub mod validation;

pub use controls::*;
pub use data::*;
pub use embeddings::{Batch as EmbeddingBatch, Vector as EmbeddingVector};
pub use metadata::*;
pub use presentation::*;
pub use request::*;
pub use timeline::*;

#[expect(
    clippy::trivially_copy_pass_by_ref,
    reason = "Serde skip predicates receive references"
)]
fn is_zero(value: &u64) -> bool {
    *value == 0
}
