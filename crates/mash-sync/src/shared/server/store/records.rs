use super::{Identity, Store};
use crate::{
    AppError,
    records::{Get, List, Page, Record},
};

impl Store {
    pub async fn list_records(&self, identity: &Identity, input: List) -> Result<Page, AppError> {
        self.history.list_records(identity, &input).await
    }

    pub async fn get_record(&self, identity: &Identity, input: Get) -> Result<Record, AppError> {
        let scope = Identity {
            node_id: input
                .node_id
                .clone()
                .unwrap_or_else(|| identity.node_id.clone()),
            ..identity.clone()
        };
        self.history.get_record(&scope, &input).await
    }
}
