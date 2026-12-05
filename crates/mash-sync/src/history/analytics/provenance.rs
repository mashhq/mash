use super::{Provenance, Query, SCOPE};
use crate::{AppError, history::database};
use mash_storage::analytics::Source;
use sqlx::{AssertSqlSafe, PgConnection, types::Json};

pub(super) async fn read(
    connection: &mut PgConnection,
    group: &str,
    context: &serde_json::Value,
    request: &Query,
) -> Result<Provenance, AppError> {
    let sql = format!("{SCOPE} SELECT row_to_json(s) FROM mash_query_data_sources s ORDER BY id");
    let rows: Vec<Json<Source>> = sqlx::query_scalar(AssertSqlSafe(sql))
        .bind(group)
        .bind(Json(context))
        .fetch_all(&mut *connection)
        .await
        .map_err(database)?;
    let sources = rows.into_iter().map(|row| row.0).collect::<Vec<_>>();
    let serialized = serde_json::to_vec(&sources)
        .map_err(|_| AppError::internal("analytical provenance could not be encoded"))?;
    let source_revision = blake3::hash(&serialized).to_hex().to_string();
    let excluded_undated_messages = if request
        .selection
        .as_ref()
        .is_some_and(|scope| scope.start.is_some() || scope.end.is_some())
    {
        let sql = format!(
            "{SCOPE} SELECT count(*) FROM mash_query_candidate_messages WHERE created_at_ms IS NULL"
        );
        let count: i64 = sqlx::query_scalar(AssertSqlSafe(sql))
            .bind(group)
            .bind(Json(context))
            .fetch_one(&mut *connection)
            .await
            .map_err(database)?;
        u64::try_from(count).map_err(|_| AppError::database_data("negative message count"))?
    } else {
        0
    };
    Ok(Provenance {
        source_revision,
        sources,
        sql: request.sql.clone(),
        parameters: request.parameters.clone(),
        executed_at: jiff::Timestamp::now().to_string(),
        scope: request.selection.clone(),
        excluded_undated_messages,
    })
}
