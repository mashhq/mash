use crate::{AppError, shared::server::Identity};
use serde::{Deserialize, Serialize};

/// Committed canonical history state for one machine.
#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct Head {
    pub instance: String,
    pub revision: i64,
    pub version: String,
    pub silver_revision: Option<mash_silver::revision::State>,
    pub source_silver: Option<mash_silver::certificate::Certificate>,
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
