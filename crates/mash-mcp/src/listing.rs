//! `list_records` arguments: a page of saved records, or the queue of those
//! that need the person.
use mash_app::core::{Operation, output::Detail};
use mash_model::AppError;
use serde::{Deserialize, Serialize};

// The `projects` tool: the same kind of read, and the person's decisions.
mod projects;

#[derive(Deserialize, Serialize, schemars::JsonSchema)]
pub(crate) struct ListRecords {
    /// compact (default) gives each record's current statement, reason, scope and sources;
    /// extended includes quotes, fingerprints, confirmations and links.
    #[serde(default)]
    pub(crate) detail: Detail,
    /// Only the records that need the person, each item with its `reason`
    /// and the records it concerns. Reads every machine in the group; pass no
    /// other filter with it.
    #[serde(default)]
    needs_review: bool,
    #[serde(flatten)]
    input: crate::records::List,
}

impl ListRecords {
    /// The read these arguments ask for.
    pub(crate) fn operation(self) -> Result<Operation, AppError> {
        if !self.needs_review {
            return Ok(Operation::Records(self.input));
        }
        let unfiltered = serde_json::to_value(crate::records::List::default()).ok();
        if serde_json::to_value(&self.input).ok() != unfiltered {
            return Err(AppError::usage(
                "needs_review reads the whole queue: pass it with detail alone",
            ));
        }
        Ok(Operation::RecordQueue(
            crate::records::queue::Request::default(),
        ))
    }
}
