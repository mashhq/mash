//! Bounded canonical history counts for a machine and provider selection.
use crate::{AppError, provider::Provider, storage::coverage::Retained};
use serde::{Deserialize, Serialize};

#[derive(Debug, Default, Deserialize, Serialize, schemars::JsonSchema)]
#[serde(default, deny_unknown_fields)]
#[schemars(rename = "HistoryCoverageRequest")]
pub struct Request {
    pub provider: Vec<Provider>,
    pub node: Vec<String>,
    /// Inclusive Unix timestamp in seconds.
    pub after: Option<i64>,
    /// Exclusive Unix timestamp in seconds.
    pub before: Option<i64>,
}

impl Request {
    pub fn validate(&self) -> Result<(), AppError> {
        crate::search_filter::Selection {
            provider: self.provider.clone(),
            node: self.node.clone(),
            after: self.after,
            before: self.before,
            ..Default::default()
        }
        .resolve("local")?;
        if self.after.zip(self.before).is_some_and(|(a, b)| a >= b) {
            return Err(AppError::usage(
                "coverage after must be earlier than before",
            ));
        }
        Ok(())
    }
}

#[derive(Debug, Deserialize, Serialize, schemars::JsonSchema)]
#[schemars(rename = "HistoryCoverageMember")]
pub struct Member {
    pub node_id: String,
    pub source_coverage: Option<mash_ingest::certificate::Certificate>,
    pub retained: Retained,
}
