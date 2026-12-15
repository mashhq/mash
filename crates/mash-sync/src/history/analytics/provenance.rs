use super::{Provenance, Query, SCOPE};
use super::{Revision, Source};
use crate::{AppError, history::database};
use sqlx::{AssertSqlSafe, PgConnection, types::Json};

/// Plan the statements that follow with hash joins, returning the setting to
/// restore. Their scoped chats are estimated at a few rows, and a nested loop
/// then compares every candidate message with every chat: an undated count
/// that takes 20 ms took 2.9 s whenever the planner chose one.
pub(super) async fn hashed(connection: &mut PgConnection) -> Result<String, AppError> {
    let before: String = sqlx::query_scalar("SELECT current_setting('enable_nestloop')")
        .fetch_one(&mut *connection)
        .await
        .map_err(database)?;
    sqlx::query("SELECT set_config('enable_nestloop','off',true)")
        .execute(&mut *connection)
        .await
        .map_err(database)?;
    Ok(before)
}

/// Restore the planner setting `hashed` returned.
pub(super) async fn restore(connection: &mut PgConnection, before: &str) -> Result<(), AppError> {
    sqlx::query("SELECT set_config('enable_nestloop',$1,true)")
        .bind(before)
        .execute(&mut *connection)
        .await
        .map_err(database)?;
    Ok(())
}

pub(super) async fn read(
    connection: &mut PgConnection,
    group: &str,
    context: &serde_json::Value,
    request: &Query,
) -> Result<Provenance, AppError> {
    let revision = revision(connection, group, context).await?;
    let excluded_undated_messages =
        undated(connection, group, context, request.selection.as_ref()).await?;
    Ok(Provenance {
        source_revision: revision.source_revision,
        sources: revision.sources,
        sql: request.sql.clone(),
        parameters: request.parameters.clone(),
        executed_at: jiff::Timestamp::now().to_string(),
        scope: request.selection.clone(),
        excluded_undated_messages,
        coverage: Vec::new(),
    })
}

pub(super) async fn undated(
    connection: &mut PgConnection,
    group: &str,
    context: &serde_json::Value,
    scope: Option<&super::QueryScope>,
) -> Result<u64, AppError> {
    if scope.is_some_and(|scope| scope.start.is_some() || scope.end.is_some()) {
        let sql = format!(
            "{SCOPE} SELECT count(*) FROM mash_query_candidate_messages WHERE created_at_ms IS NULL AND partition_key=0"
        );
        let count: i64 = sqlx::query_scalar(AssertSqlSafe(sql))
            .bind(group)
            .bind(Json(context))
            .fetch_one(&mut *connection)
            .await
            .map_err(database)?;
        u64::try_from(count).map_err(|_| AppError::database_data("negative message count"))
    } else {
        Ok(0)
    }
}

/// User messages with dialogue that an agent or program wrote, which a text
/// selection leaves out: dated ones in its range and undated ones.
pub(super) async fn automated(
    connection: &mut PgConnection,
    group: &str,
    context: &serde_json::Value,
) -> Result<u64, AppError> {
    let sql = format!(
        "{SCOPE} SELECT count(*) FROM mash_query_candidate_messages
         WHERE origin<>'person' AND has_dialogue
           AND ((created_at_ms IS NOT NULL
                 AND ($2->'selection'->>'start' IS NULL OR partition_key>=($2->'selection'->>'start')::bigint)
                 AND ($2->'selection'->>'end' IS NULL OR partition_key<($2->'selection'->>'end')::bigint))
                OR (partition_key=0 AND created_at_ms IS NULL))"
    );
    let count: i64 = sqlx::query_scalar(AssertSqlSafe(sql))
        .bind(group)
        .bind(Json(context))
        .fetch_one(&mut *connection)
        .await
        .map_err(database)?;
    u64::try_from(count).map_err(|_| AppError::database_data("negative message count"))
}

pub(super) async fn revision(
    connection: &mut PgConnection,
    group: &str,
    context: &serde_json::Value,
) -> Result<Revision, AppError> {
    // Revision identity depends on the selected machines. Content filters do
    // not require reloading history to check whether a result is still current.
    let context = serde_json::json!({"nodes": context["nodes"]});
    let sql = format!("{SCOPE} SELECT row_to_json(s) FROM mash_query_data_sources s ORDER BY id");
    let rows: Vec<Json<Source>> = sqlx::query_scalar(AssertSqlSafe(sql))
        .bind(group)
        .bind(Json(&context))
        .fetch_all(&mut *connection)
        .await
        .map_err(database)?;
    let sources = rows.into_iter().map(|row| row.0).collect::<Vec<_>>();
    let serialized = serde_json::to_vec(&sources)
        .map_err(|_| AppError::internal("analytical provenance could not be encoded"))?;
    let source_revision = blake3::hash(&serialized).to_hex().to_string();
    Ok(Revision {
        source_revision,
        sources,
    })
}

pub(super) async fn warnings(
    connection: &mut PgConnection,
    group: &str,
    context: &serde_json::Value,
) -> Result<Vec<String>, AppError> {
    let sql = format!(
        "{SCOPE} SELECT EXISTS(SELECT 1 FROM mash_query_candidate_messages WHERE analytical_nul
         AND ($2->'selection'->>'text' IS NULL OR ((role='user' OR ($2->'selection'->>'text'='dialogue' AND role='assistant')) AND origin='person' AND coalesce(dialogue_text,content)<>''))
         AND ((created_at_ms IS NOT NULL
               AND ($2->'selection'->>'start' IS NULL OR partition_key>=($2->'selection'->>'start')::bigint)
               AND ($2->'selection'->>'end' IS NULL OR partition_key<($2->'selection'->>'end')::bigint))
              OR (partition_key=0 AND created_at_ms IS NULL
                  AND (($2->'selection'->>'start' IS NULL AND $2->'selection'->>'end' IS NULL)
                       OR $2->'selection'->>'text' IS NOT NULL))))
         OR EXISTS(SELECT 1 FROM mash_query_data_memories selected
             JOIN mash_analytics_v1.memories memory USING(source_id,id,revision)
             WHERE memory.analytical_nul)"
    );
    let has_nul: bool = sqlx::query_scalar(AssertSqlSafe(sql))
        .bind(group)
        .bind(Json(context))
        .fetch_one(connection)
        .await
        .map_err(database)?;
    Ok(if has_nul {
        vec!["Selected history contains NUL characters. Analytical text displays them as ␀ (U+2400). Canonical transcript and archive values preserve the original bytes.".into()]
    } else {
        Vec::new()
    })
}
