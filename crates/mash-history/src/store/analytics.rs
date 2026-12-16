use super::{Identity, Store};
use crate::{AppError, history::analytics};

impl Store {
    pub async fn query(
        &self,
        identity: &Identity,
        request: crate::history_query::Request,
        timeout: std::time::Duration,
    ) -> Result<serde_json::Value, AppError> {
        let query = analytics::declarative::compile(&request, timeout)?;
        let result = self
            .history
            .analyze(identity, std::slice::from_ref(&identity.node_id), &query)
            .await?;
        let columns = result
            .columns
            .into_iter()
            .map(|column| column.name)
            .collect::<Vec<_>>();
        let rows = result
            .rows
            .into_iter()
            .map(|row| {
                columns
                    .iter()
                    .cloned()
                    .zip(row)
                    .collect::<std::collections::BTreeMap<_, _>>()
            })
            .collect::<Vec<_>>();
        Ok(serde_json::json!({"columns":columns,"rows":rows,"truncated":result.truncated}))
    }
}
