//! The `extract_records` and `find_record_matches` inputs: the same flat
//! record fields, several to a batch or one to match.
use super::{State, body, given, invalid, object};
use crate::records::{
    Citation, DecidedBy, DuplicatePolicy, Kind, Review, Scope, TopicIcon, extraction, matches,
};
use mash_model::AppError;
use rmcp::schemars;
use serde::{Deserialize, Serialize};
use serde_json::Value;

with_record_fields! {
    /// One candidate record in an `extract_records` batch.
    Draft {
        /// The messages of this chat that support it: each a quote with `message_id`.
        #[serde(
            default,
            deserialize_with = "given",
            skip_serializing_if = "Option::is_none"
        )]
        evidence: Option<Vec<Citation>>,
        /// report (default) an identical live record, or reuse it.
        #[serde(
            default,
            deserialize_with = "given",
            skip_serializing_if = "Option::is_none"
        )]
        on_duplicate: Option<DuplicatePolicy>,
    }
}

with_record_fields! {
    /// What `find_record_matches` takes: the record about to be created.
    Find {
        /// Where the record would apply; matches are in this exact scope.
        scope: Scope,
    }
}

/// What `extract_records` takes.
#[derive(Deserialize, Serialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub(crate) struct Extract {
    /// A stable ID for this batch, so a retry is safe.
    operation_id: String,
    /// Where the records apply.
    scope: Scope,
    /// The reviewed chat; every citation must be in it.
    chat_id: String,
    /// From `get_extraction_checkpoint`; a changed chat rejects the batch.
    source_fingerprint: String,
    /// The candidates, each with a record's fields at its own top level.
    /// Empty records a review with no conclusions.
    records: Vec<Draft>,
}

impl Extract {
    /// The typed batch, each candidate grouped into its body.
    pub(crate) fn request(self) -> Result<extraction::Request, AppError> {
        let tool = "extract_records";
        let mut batch = object(tool, &self)?;
        let drafts = match batch.remove("records") {
            Some(Value::Array(drafts)) => drafts,
            _ => Vec::new(),
        };
        let records: Vec<Value> = drafts
            .into_iter()
            .filter_map(|draft| match draft {
                Value::Object(mut draft) => {
                    let body = body(&mut draft);
                    draft.insert("body".into(), body);
                    draft
                        .entry("evidence")
                        .or_insert_with(|| Value::Array(Vec::new()));
                    Some(Value::Object(draft))
                }
                _ => None,
            })
            .collect();
        batch.insert("records".into(), Value::Array(records));
        serde_json::from_value(Value::Object(batch)).map_err(|error| invalid(tool, &error))
    }
}

impl Find {
    /// The typed request: the scope and the record's body.
    pub(crate) fn request(self) -> Result<matches::Request, AppError> {
        let tool = "find_record_matches";
        let mut request = object(tool, &self)?;
        let body = body(&mut request);
        request.insert("body".into(), body);
        serde_json::from_value(Value::Object(request)).map_err(|error| invalid(tool, &error))
    }
}
