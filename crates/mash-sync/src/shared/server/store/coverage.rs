use super::{Identity, Store};
use crate::{AppError, shared::protocol::coverage};

impl Store {
    pub async fn coverage(
        &self,
        identity: &Identity,
        request: &coverage::Request,
    ) -> Result<Vec<coverage::Member>, AppError> {
        self.history.coverage(identity, request).await
    }
}
