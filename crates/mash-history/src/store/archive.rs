use super::{Identity, Store};
use crate::{AppError, shared::protocol::archive};
use std::path::Path;

impl Store {
    pub async fn export_archive(
        &self,
        identity: &Identity,
        path: &Path,
    ) -> Result<archive::Manifest, AppError> {
        self.archive_membership(identity)?;
        self.history.export_archive(identity, path).await
    }

    pub async fn import_archive(
        &self,
        identity: &Identity,
        request: &archive::Import,
        path: &Path,
    ) -> Result<archive::Receipt, AppError> {
        #[cfg(any(test, feature = "test-support"))]
        let _publication = self.publication_fence().await;
        let _node = self.lock(identity).await?;
        self.archive_membership(identity)?;
        self.views.views_configuration(identity).await?;
        let before = self.head_revision(identity).await?;
        let receipt = self.history.import_archive(identity, request, path).await?;
        let revision = self.head_revision(identity).await?;
        if revision != before {
            self.events.announce_all(identity, revision, true);
        }
        if !self.views_current(identity).await? {
            self.refresh_search(identity).await?;
        }
        Ok(receipt)
    }

    fn archive_membership(&self, identity: &Identity) -> Result<(), AppError> {
        if !self.nodes(&identity.group_id).contains(&identity.node_id) {
            return Err(AppError::configuration(
                "machine is not admitted to this server",
            ));
        }
        Ok(())
    }
}
