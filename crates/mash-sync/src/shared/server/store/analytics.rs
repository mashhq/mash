use super::{Identity, Store};
use crate::AppError;

impl Store {
    /// Run a typed, read-only query over this node's shared silver. The
    /// connection gets the same views, `query_only`, authorizer and budgets as a
    /// local query; it is opened per call and discarded.
    pub async fn query(
        &self,
        identity: &Identity,
        request: crate::silver_query::Request,
        timeout: std::time::Duration,
    ) -> Result<serde_json::Value, AppError> {
        // Installing the query's authorizer needs the connection to itself.
        let silver = self.silver.clone();
        let identity = identity.clone();
        crate::blocking(move || {
            let mut connection = silver.connect(&identity)?;
            crate::silver_query::run_request_on(&mut connection, &request, timeout)
        })
        .await
    }

    pub async fn analytics(
        &self,
        mut identities: Vec<Identity>,
    ) -> Result<mash_storage::analytics::Snapshot, AppError> {
        identities.sort_by(|left, right| left.node_id.cmp(&right.node_id));
        identities.dedup_by(|left, right| left.node_id == right.node_id);
        let silver = self.silver.clone();
        crate::blocking(move || {
            let started = std::time::Instant::now();
            let mut merged = mash_storage::analytics::Snapshot::merge(Vec::new())?;
            for identity in &identities {
                if started.elapsed() > std::time::Duration::from_secs(110) {
                    return Err(AppError::usage(
                        "shared analytics source exceeded its complete-snapshot time limit",
                    ));
                }
                merged = mash_storage::analytics::Snapshot::merge(vec![
                    merged,
                    silver.analytics(identity)?,
                ])?;
            }
            Ok(merged)
        })
        .await
    }
}
