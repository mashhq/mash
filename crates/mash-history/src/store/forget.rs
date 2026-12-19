use super::{Identity, Store};
use crate::{
    AppError,
    shared::protocol::{Forget, ForgetResult},
};

impl Store {
    pub async fn forget(
        &self,
        identity: &Identity,
        request: Forget,
    ) -> Result<ForgetResult, AppError> {
        let target = Identity {
            node_id: request.node_id.unwrap_or_else(|| identity.node_id.clone()),
            ..identity.clone()
        };
        #[cfg(any(test, feature = "test-support"))]
        let _publication = self.publication_fence().await;
        let _node = self.lock(&target).await?;
        self.views.views_configuration(&target).await?;
        let result = self.history.forget(&target, &request.id).await?;
        self.forget_chapters(&target, &request.id);
        if result.forgotten {
            self.events.announce_all(&target, result.revision, true);
            self.refresh_search(&target).await?;
        }
        Ok(result)
    }
}
