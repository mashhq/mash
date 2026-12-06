//! Public connection details. Credentials stay in the node configuration.
use serde::Serialize;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, schemars::JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub enum ConnectionState {
    Unchecked,
    Ready,
    Unavailable,
}

#[derive(Debug, Clone, Serialize, schemars::JsonSchema)]
pub struct ServerConnection {
    pub url: String,
    pub node: String,
    pub group: String,
    pub state: ConnectionState,
    pub message: Option<String>,
}

impl From<&super::SharedConfig> for ServerConnection {
    fn from(config: &super::SharedConfig) -> Self {
        Self {
            url: config.api_url.clone(),
            node: config.node_id.clone(),
            group: config.group_id.clone(),
            state: ConnectionState::Unchecked,
            message: None,
        }
    }
}
