//! Collect the result statement's actual plan under the fixture's reader.
use super::{
    AppError, HistoryStore, Identity, Query, bounded_statement, check_request, database,
    parameters, prefer_result_joins, scoped_statement,
};
use serde_json::Value;
use sqlx::{AssertSqlSafe, types::Json};

impl HistoryStore {
    pub async fn explain_for_test(
        &self,
        identity: &Identity,
        request: &Query,
    ) -> Result<Value, AppError> {
        let allowed_nodes = std::slice::from_ref(&identity.node_id);
        let nodes = request.nodes.as_deref().unwrap_or(allowed_nodes);
        let checked = check_request(request, nodes, allowed_nodes)?;
        let group = &identity.group_id;
        let context = serde_json::json!({"nodes": nodes, "selection": request.selection});
        let (arguments, _) = parameters::arguments(group, &context, &checked, request)?;
        let mut session = self
            .analytics_session(group, nodes, request.limits.timeout_ms)
            .await?;
        let connection = session.connection();
        prefer_result_joins(connection, &checked).await?;
        let (query, _) = scoped_statement(&checked);
        let (bounded, _) = bounded_statement(&query, request);
        let sql = format!("EXPLAIN (ANALYZE, BUFFERS, TIMING OFF, FORMAT JSON) {bounded}");
        let Json(plan) = sqlx::query_scalar_with(AssertSqlSafe(sql), arguments)
            .fetch_one(connection)
            .await
            .map_err(database)?;
        session.finish().await?;
        Ok(plan)
    }
}
