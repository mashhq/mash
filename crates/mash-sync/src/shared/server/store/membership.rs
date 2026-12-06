//! Machines joining and leaving a running store: whether it serves a group,
//! admitting a machine added while it runs, and what one machine published.
use super::Store;
use crate::AppError;
use crate::shared::server::Identity;

/// What one machine has published to this server.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize, schemars::JsonSchema)]
pub struct Published {
    pub instance: String,
    pub chats: u64,
    pub messages: u64,
    pub last_synced_at: Option<String>,
}

impl Store {
    /// Configured nodes of one group, in identity order.
    pub fn nodes(&self, group: &str) -> Vec<String> {
        self.members.lock().map_or_default(|members| {
            let mut nodes = members
                .iter()
                .filter(|(candidate, _)| candidate == group)
                .map(|(_, node)| node.clone())
                .collect::<Vec<_>>();
            nodes.sort();
            nodes
        })
    }

    /// Whether this running store serves a group, so a machine added to it
    /// can be admitted without a restart.
    pub fn serves(&self, group: &str) -> bool {
        self.members
            .lock()
            .is_ok_and(|members| members.iter().any(|(candidate, _)| candidate == group))
    }

    /// Admit a machine added to a group this store serves.
    pub async fn admit(&self, identity: &Identity) -> Result<(), AppError> {
        if !self.serves(&identity.group_id) {
            return Err(AppError::configuration("server does not serve this group"));
        }
        self.history.admit(identity).await?;
        self.members
            .lock()
            .map_err(|_| AppError::internal("server membership lock poisoned"))?
            .insert((identity.group_id.clone(), identity.node_id.clone()));
        Ok(())
    }

    /// The upload identity and history retained under one machine name.
    pub async fn published(&self, identity: &Identity) -> Result<Option<Published>, AppError> {
        let Some(head) = self.head(identity).await? else {
            return Ok(None);
        };
        let counts = self.history.counts(identity).await?;
        Ok(Some(Published {
            instance: self
                .history
                .publisher(identity)
                .await?
                .unwrap_or(head.instance),
            chats: counts.chats,
            messages: counts.messages,
            last_synced_at: head.last_synced_at,
        }))
    }
}
