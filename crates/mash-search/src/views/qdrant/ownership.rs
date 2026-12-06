//! Service ownership markers for hashed Qdrant collection names.
//! Existing markers must name the same service group before they are updated.
use super::{AppError, Store, api, collection, point_id};
use serde::{Deserialize, Serialize};

/// The marker's point ID, the same in every `_state` collection.
pub fn owner_id() -> String {
    point_id(&["owner"])
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum OwnerKind {
    /// A service; `group` is the group it serves.
    Server,
}

/// The marker a group's owner writes. `kind` is always "owner", so the point
/// can never be mistaken for a node's views record in the same collection.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Owner {
    kind: Marker,
    pub owner: OwnerKind,
    /// The group the service keeps.
    pub group: String,
    /// The machine that wrote the marker.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub host: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "lowercase")]
enum Marker {
    Owner,
}

impl Owner {
    pub fn server(group: &str, host: Option<String>) -> Self {
        Self {
            kind: Marker::Owner,
            owner: OwnerKind::Server,
            group: group.to_owned(),
            host,
        }
    }
}

impl Store {
    /// Write (or rewrite, unchanged) the group's owner marker.
    pub async fn record_owner(&self, group_id: &str, owner: &Owner) -> Result<(), AppError> {
        if owner.group != group_id {
            return Err(AppError::configuration("Qdrant owner names another group"));
        }
        let state = collection(group_id, true);
        let points = self
            .api
            .retrieve::<serde_json::Value>(&state, &[owner_id()])
            .await?;
        for point in points {
            let existing: Owner = serde_json::from_value(point.payload).map_err(|_| {
                AppError::configuration(format!("{state} has an incompatible owner marker"))
            })?;
            if existing.group != group_id {
                return Err(AppError::configuration(format!(
                    "{state} belongs to another group"
                )));
            }
        }
        self.api
            .upsert(
                &state,
                &api::Upsert {
                    points: vec![api::Point {
                        id: owner_id(),
                        vector: api::Vectors::default(),
                        payload: owner,
                    }],
                },
            )
            .await
    }
}

/// The host name markers record, when the system reports one.
pub fn host_name() -> Option<String> {
    let name = std::env::var("HOSTNAME")
        .ok()
        .or_else(|| std::fs::read_to_string("/etc/hostname").ok())
        .or_else(|| std::env::var("COMPUTERNAME").ok())?;
    let name = name.trim();
    (!name.is_empty()).then(|| name.to_owned())
}
