use super::{Query, ResultSet, SCOPE, TOOLS, output, parameters, provenance};
use crate::{
    AppError,
    history::{HistoryStore, database},
    shared::server::Identity,
};
use futures_util::TryStreamExt;
use sqlx::{AssertSqlSafe, Executor, Row, SqlSafeStr, Statement};
use std::time::Duration;
use tokio::sync::Semaphore;

pub(super) static CAPACITY: Semaphore = Semaphore::const_new(2);

impl HistoryStore {
    /// Execute against one repeatable, read-only view of the authenticated
    /// machines. Authorization is applied before the user's SQL can see rows.
    pub async fn analyze(
        &self,
        identity: &Identity,
        allowed_nodes: &[String],
        request: &Query,
    ) -> Result<ResultSet, AppError> {
        request.validate()?;
        let nodes = request.nodes.as_deref().unwrap_or(allowed_nodes);
        if nodes.len() > 1024 || nodes.iter().any(|node| !allowed_nodes.contains(node)) {
            return Err(AppError::usage(
                "analytical machine selection is unavailable",
            ));
        }
        let checked = parameters::check(request)?;
        let context = serde_json::json!({"nodes": nodes, "selection": request.selection});
        tokio::time::timeout(
            Duration::from_millis(u64::from(request.limits.timeout_ms)),
            async {
                let _permit = CAPACITY
                    .acquire()
                    .await
                    .map_err(|_| AppError::internal("analytical service is closed"))?;
                self.execute_analysis(&identity.group_id, &context, request, &checked)
                    .await
            },
        )
        .await
        .map_err(|_| AppError::usage("analytical query exceeded its time limit"))?
    }

    async fn execute_analysis(
        &self,
        group: &str,
        context: &serde_json::Value,
        request: &Query,
        checked: &super::sql::CheckedQuery,
    ) -> Result<ResultSet, AppError> {
        let mut transaction = self.pool.begin().await.map_err(database)?;
        sqlx::query("SET TRANSACTION ISOLATION LEVEL REPEATABLE READ, READ ONLY")
            .execute(&mut *transaction)
            .await
            .map_err(database)?;
        sqlx::query("SELECT set_config('search_path','pg_catalog',true),set_config('TimeZone','UTC',true),set_config('statement_timeout',$1,true),set_config('work_mem','4MB',true)")
            .bind(format!("{}ms",request.limits.timeout_ms)).execute(&mut *transaction).await.map_err(database)?;
        let (arguments, types) = parameters::arguments(group, context, checked, request)?;
        let query = format!(
            "{SCOPE}{TOOLS} SELECT * FROM ({}) mash_query_answer",
            checked.sql
        );
        let statement = transaction
            .prepare_with(AssertSqlSafe(query.clone()).into_sql_str(), &types)
            .await
            .map_err(database)?;
        let columns = output::columns(statement.columns())?;
        let provenance = provenance::read(&mut transaction, group, context, request).await?;
        let mut result = ResultSet {
            columns,
            rows: Vec::new(),
            truncated: false,
            provenance,
            warnings: Vec::new(),
        };
        let mut bytes = serde_json::to_vec(&result)
            .map_err(|_| AppError::internal("analytical result could not be encoded"))?
            .len();
        let maximum_bytes = request.limits.max_bytes as usize;
        if bytes > maximum_bytes {
            return Err(AppError::usage(
                "analytical result metadata exceeds its byte limit",
            ));
        }
        // The wire receives at most one bounded scalar JSON row at a time.
        // Both LIMIT and the payload check are service-owned numeric values.
        let bounded = format!(
            "SELECT CASE WHEN octet_length(row_to_json(result)::text)<={maximum_bytes} THEN row_to_json(result)::text END FROM ({query}) result LIMIT {}",
            request.limits.max_rows + 1
        );
        let mut stream =
            sqlx::query_with(AssertSqlSafe(bounded), arguments).fetch(&mut *transaction);
        while let Some(row) = stream.try_next().await.map_err(database)? {
            let text: Option<String> = row.try_get(0).map_err(database)?;
            let Some(text) = text else {
                result.truncated = true;
                break;
            };
            let row = output::row(&text, &result.columns)?;
            let size = serde_json::to_vec(&row)
                .map_err(|_| AppError::internal("analytical row could not be encoded"))?
                .len()
                + 1;
            if result.rows.len() >= request.limits.max_rows as usize || bytes + size > maximum_bytes
            {
                result.truncated = true;
                break;
            }
            bytes += size;
            result.rows.push(row);
        }
        drop(stream);
        transaction.rollback().await.map_err(database)?;
        Ok(result)
    }
}
