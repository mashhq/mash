//! Tools offered and executed by the caller for one Mashy request.
use crate::AppError;
pub use mash_model::assistant_tools::CallerTool;
use mash_model::assistant_tools::{valid_name, validate_tools};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use std::collections::BTreeSet;

pub const MAX_REQUESTS: usize = 4;
const MAX_RESULT_BYTES: usize = 8_000;

#[derive(Default, Deserialize, Serialize, schemars::JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct CallerTools {
    pub tool_set: Option<String>,
    pub tools: Vec<CallerTool>,
    pub tool_results: Vec<CallerToolResult>,
}

#[derive(Debug, PartialEq, Deserialize, Serialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct CallerToolRequest {
    /// Unique within the returned batch.
    pub id: u8,
    pub name: String,
    pub arguments: Map<String, Value>,
}

#[derive(Deserialize, Serialize, schemars::JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum CallerToolStatus {
    Ok,
    Error,
    Declined,
}

#[derive(Deserialize, Serialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct CallerToolResult {
    /// The ID from Mashy's request in the preceding handoff.
    pub id: u8,
    pub name: String,
    pub status: CallerToolStatus,
    /// Evidence relevant to the question, including a source when available.
    pub content: String,
}

impl CallerTools {
    pub fn is_empty(&self) -> bool {
        self.tool_set.is_none() && self.tools.is_empty() && self.tool_results.is_empty()
    }

    pub fn validate(&self) -> Result<(), AppError> {
        if self
            .tool_set
            .as_deref()
            .is_some_and(|name| !valid_name(name) || !self.tools.is_empty())
        {
            return Err(AppError::usage(
                "provide either a registered Mashy tool set or inline tools",
            ));
        }
        validate_tools(&self.tools)?;
        if self.tool_results.len() > MAX_REQUESTS {
            return Err(AppError::usage("too many Mashy caller tool results"));
        }
        let mut ids = BTreeSet::new();
        for result in &self.tool_results {
            if !valid_name(&result.name)
                || !(1..=MAX_REQUESTS).contains(&usize::from(result.id))
                || !ids.insert(result.id)
                || result.content.len() > MAX_RESULT_BYTES
            {
                return Err(AppError::usage(
                    "caller tool results need distinct request IDs, valid names and bounded content",
                ));
            }
        }
        Ok(())
    }
}
