use crate::{AppError, shared::server::Identity};
use serde::{Deserialize, Serialize};

/// Committed canonical history state for one machine, stored as the
/// machine's `head` document. The two keys keep the names history stored
/// under before Mash stopped calling it "silver", so existing heads, the
/// analytical scope that reads them and reflection fingerprints stay valid.
#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct Head {
    pub instance: String,
    pub revision: i64,
    pub version: String,
    #[serde(rename = "silver_revision")]
    pub history_state: Option<mash_ingest::revision::State>,
    #[serde(rename = "source_silver")]
    pub source_coverage: Option<mash_ingest::certificate::Certificate>,
    pub last_synced_at: Option<String>,
    pub last_updated_at: Option<String>,
}

pub fn now() -> String {
    let time = jiff::Timestamp::now();
    format!(
        "{}.{:06}Z",
        time.strftime("%Y-%m-%dT%H:%M:%S"),
        time.subsec_microsecond()
    )
}

pub fn token() -> Result<String, AppError> {
    let mut random = [0u8; 32];
    getrandom::fill(&mut random).map_err(|_| AppError::internal("create history token"))?;
    Ok(blake3::hash(&random).to_hex().to_string())
}

pub fn node_identity(group: &str, node: &str) -> Identity {
    Identity {
        group_id: group.to_owned(),
        node_id: node.to_owned(),
        generation: String::new(),
        dimensions: 0,
    }
}
