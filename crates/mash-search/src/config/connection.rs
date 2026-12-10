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
    /// The service's release and protocol window, as its answers state
    /// them, and whether it serves this machine. Absent when it did not
    /// answer, or runs a Mash from before protocol versions.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub service: Option<mash_model::service_protocol::Service>,
}

impl From<&super::SharedConfig> for ServerConnection {
    fn from(config: &super::SharedConfig) -> Self {
        Self {
            url: config.api_url.clone(),
            node: config.node_id.clone(),
            group: config.group_id.clone(),
            state: ConnectionState::Unchecked,
            message: None,
            service: None,
        }
    }
}
