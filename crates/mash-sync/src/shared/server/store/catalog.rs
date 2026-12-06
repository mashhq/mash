//! Chat catalogues across a group's node silvers: every published chat with
//! the subagent marker its node published, and each parent's subagent count.
use super::{Identity, Store};
use crate::AppError;
use crate::chat_catalog::{Chat, Collector, Page, Request};
use crate::history;

impl Store {
    pub async fn list_chats(&self, identity: &Identity, input: Request) -> Result<Page, AppError> {
        let mut collector = Collector::new(input.clone())?;
        for chat in self.catalog(identity, &input).await? {
            collector.push(chat);
        }
        Ok(collector.finish())
    }

    /// Rows carry markers, so `exclude_subagents` and folding work for
    /// other machines' chats as they do for this machine's.
    pub async fn catalog(
        &self,
        identity: &Identity,
        input: &Request,
    ) -> Result<Vec<Chat>, AppError> {
        let mut chats = Vec::new();
        for node in self.heads(&identity.group_id).await?.into_keys() {
            if !input.admits_node(&node, &identity.node_id) {
                continue;
            }
            let scope = history::node_identity(&identity.group_id, &node);
            chats.extend(self.history.catalog(&scope).await?);
        }
        Ok(chats)
    }
}

/// Rows as clients older than published markers read them: they reject the
/// marker and count fields. Applied after any exclusion, which still holds.
pub fn without_subagents(chats: &mut [Chat]) {
    for chat in chats {
        chat.metadata.subagent = None;
        chat.subagents = 0;
    }
}
