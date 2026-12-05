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
        identities: Vec<Identity>,
    ) -> Result<mash_storage::analytics::Snapshot, AppError> {
        self.analytics_filtered(identities, None, None, None).await
    }

    pub async fn analytics_selected(
        &self,
        identities: Vec<Identity>,
        selection: mash_storage::analytics::Selection,
    ) -> Result<mash_storage::analytics::Snapshot, AppError> {
        selection.validate()?;
        self.analytics_filtered(identities, Some(selection), None, None)
            .await
    }

    pub async fn analytics_scoped(
        &self,
        identities: Vec<Identity>,
        scope: mash_storage::analytics::SnapshotScope,
    ) -> Result<mash_storage::analytics::Snapshot, AppError> {
        scope.validate()?;
        self.analytics_filtered(identities, None, Some(scope), None)
            .await
    }

    pub async fn analytics_planned(
        &self,
        identities: Vec<Identity>,
        plan: mash_storage::analytics::ReadPlan,
    ) -> Result<mash_storage::analytics::Snapshot, AppError> {
        plan.validate()?;
        self.analytics_filtered(identities, None, None, Some(plan))
            .await
    }

    async fn analytics_filtered(
        &self,
        mut identities: Vec<Identity>,
        selection: Option<mash_storage::analytics::Selection>,
        scope: Option<mash_storage::analytics::SnapshotScope>,
        plan: Option<mash_storage::analytics::ReadPlan>,
    ) -> Result<mash_storage::analytics::Snapshot, AppError> {
        identities.sort_by(|left, right| left.node_id.cmp(&right.node_id));
        identities.dedup_by(|left, right| left.node_id == right.node_id);
        let silver = self.silver.clone();
        crate::blocking(move || {
            let started = std::time::Instant::now();
            let mut merged = mash_storage::analytics::Snapshot::merge(Vec::new())?;
            if let Some(plan) = &plan {
                let mut tables = plan.tables.clone();
                tables.insert(mash_storage::analytics::Table::Sources);
                merged.loaded_tables = Some(tables);
                merged.scope.clone_from(&plan.selection);
                merged = mash_storage::analytics::Snapshot::merge(vec![merged])?;
            }
            for identity in &identities {
                if started.elapsed() > std::time::Duration::from_secs(110) {
                    return Err(AppError::usage(
                        "shared analytics source exceeded its complete-snapshot time limit",
                    ));
                }
                let snapshot = match (&selection, &scope, &plan) {
                    (_, _, Some(plan)) => silver.analytics_planned(identity, plan)?,
                    (_, Some(scope), _) => silver.analytics_scoped(identity, scope)?,
                    (Some(selection), _, _) => silver.analytics_selected(identity, selection)?,
                    (None, None, None) => silver.analytics(identity)?,
                };
                merged = mash_storage::analytics::Snapshot::merge(vec![merged, snapshot])?;
            }
            Ok(merged)
        })
        .await
    }
}
