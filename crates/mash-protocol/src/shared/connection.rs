//! Machine enrollment requests and the operator's approval.
use serde::{Deserialize, Serialize};

#[derive(Deserialize, Serialize, schemars::JsonSchema)]
#[schemars(rename = "ConnectionRequest")]
#[serde(deny_unknown_fields)]
pub struct Start {
    pub node_id: String,
    pub secret: String,
}

#[derive(Deserialize, Serialize, schemars::JsonSchema)]
#[schemars(rename = "ConnectionReceipt")]
#[serde(deny_unknown_fields)]
pub struct Receipt {
    pub secret: String,
}

#[derive(Clone, Deserialize, Serialize, schemars::JsonSchema)]
#[schemars(rename = "PendingConnection")]
pub struct Pending {
    pub code: String,
    pub node_id: String,
    pub expires_at: u64,
}

#[derive(Deserialize, Serialize, schemars::JsonSchema)]
#[schemars(rename = "ConnectionRequestStatus")]
#[serde(tag = "status", rename_all = "kebab-case")]
pub enum Status {
    Pending,
    Approved { group_id: String, node_id: String },
    Expired,
}

#[derive(Deserialize, Serialize, schemars::JsonSchema)]
#[schemars(rename = "ConnectionApproval")]
#[serde(deny_unknown_fields)]
pub struct Approval {
    pub code: String,
    pub group_id: String,
    #[serde(default)]
    pub replace: bool,
}
