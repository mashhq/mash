use super::{
    Query, ResultSet, SCOPE, TOOLS, failure, output, parameters, provenance,
    sql::CheckedQuery,
    trace::{TracePhase, phase},
};
use crate::{
    AppError,
    history::{HistoryStore, database},
    shared::server::Identity,
};
use futures_util::TryStreamExt;
use sqlx::{
    AssertSqlSafe, Executor, PgConnection, Row, SqlSafeStr, Statement, postgres::PgArguments,
};
use std::time::{Duration, Instant};
use tokio::sync::Semaphore;

#[cfg(feature = "test-support")]
mod plans;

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
        self.analyze_measured(identity, allowed_nodes, request)
            .await
            .map(|(result, _)| result)
    }

    /// As [`Self::analyze`], without counting how many selected chats have
    /// the derived fields the query reads: for a service read that bounds
    /// its own rows and is asked again and again, such as a graph node's
    /// links, where counting the coverage would cost more than the read.
    pub async fn analyze_uncovered(
        &self,
        identity: &Identity,
        allowed_nodes: &[String],
        request: &Query,
    ) -> Result<ResultSet, AppError> {
        self.analyze_with(identity, allowed_nodes, request, false)
            .await
            .map(|(result, _)| result)
    }

    pub(super) async fn analyze_measured(
        &self,
        identity: &Identity,
        allowed_nodes: &[String],
        request: &Query,
    ) -> Result<(ResultSet, super::BuilderTiming), AppError> {
        self.analyze_with(identity, allowed_nodes, request, true)
            .await
    }

    async fn analyze_with(
        &self,
        identity: &Identity,
        allowed_nodes: &[String],
        request: &Query,
        covered: bool,
    ) -> Result<(ResultSet, super::BuilderTiming), AppError> {
        phase(
            TracePhase::Query,
            Box::pin(self.analyze_scoped(identity, allowed_nodes, request, covered)),
        )
        .await
    }

    async fn analyze_scoped(
        &self,
        identity: &Identity,
        allowed_nodes: &[String],
        request: &Query,
        covered: bool,
    ) -> Result<(ResultSet, super::BuilderTiming), AppError> {
        let started = Instant::now();
        let nodes = request.nodes.as_deref().unwrap_or(allowed_nodes);
        let checked = phase(TracePhase::Validate, async {
            check_request(request, nodes, allowed_nodes)
        })
        .await?;
        let context = serde_json::json!({"nodes": nodes, "selection": request.selection});
        tokio::time::timeout(
            Duration::from_millis(u64::from(request.limits.timeout_ms)),
            async {
                let waiting = Instant::now();
                let _permit = phase(TracePhase::Queue, async {
                    CAPACITY
                        .acquire()
                        .await
                        .map_err(|_| AppError::internal("analytical service is closed"))
                })
                .await?;
                let queue = waiting.elapsed().as_secs_f64() * 1000.0;
                let executing = Instant::now();
                let result = self
                    .execute_analysis(
                        &identity.group_id,
                        nodes,
                        &context,
                        request,
                        &checked,
                        covered,
                    )
                    .await?;
                Ok((
                    result,
                    super::BuilderTiming {
                        queue,
                        database: executing.elapsed().as_secs_f64() * 1000.0,
                        total: started.elapsed().as_secs_f64() * 1000.0,
                    },
                ))
            },
        )
        .await
        .map_err(|_| {
            AppError::query_timeout(Duration::from_millis(u64::from(request.limits.timeout_ms)))
        })?
    }

    async fn execute_analysis(
        &self,
        group: &str,
        nodes: &[String],
        context: &serde_json::Value,
        request: &Query,
        checked: &CheckedQuery,
        covered: bool,
    ) -> Result<ResultSet, AppError> {
        let mut session = phase(
            TracePhase::Session,
            self.analytics_session(group, nodes, request.limits.timeout_ms),
        )
        .await?;
        let transaction = session.connection();
        let (arguments, types) = parameters::arguments(group, context, checked, request)?;
        let (query, offset) = scoped_statement(checked);
        let mut sent = failure::Sent {
            written: &request.sql,
            checked,
            offset,
            timeout_ms: request.limits.timeout_ms,
        };
        let columns = phase(TracePhase::Prepare, async {
            let statement = transaction
                .prepare_with(AssertSqlSafe(query.clone()).into_sql_str(), &types)
                .await
                .map_err(|error| failure::explain(error, &sent))?;
            output::columns(statement.columns())
        })
        .await?;
        let planner = phase(TracePhase::ProvenancePlan, provenance::hashed(transaction)).await?;
        let mut provenance = phase(
            TracePhase::Provenance,
            provenance::read(transaction, group, context, request),
        )
        .await?;
        if covered {
            provenance.coverage = phase(
                TracePhase::Coverage,
                super::derived_coverage::read(
                    transaction,
                    group,
                    context,
                    &super::derived_coverage::used(checked),
                ),
            )
            .await?;
        }
        let mut result = ResultSet {
            columns,
            rows: Vec::new(),
            truncated: false,
            provenance,
            warnings: phase(
                TracePhase::Warnings,
                provenance::warnings(transaction, group, context),
            )
            .await?,
        };
        phase(
            TracePhase::ProvenancePlanRestore,
            provenance::restore(transaction, &planner),
        )
        .await?;
        let maximum_bytes = request.limits.max_bytes as usize;
        let bytes = phase(TracePhase::ResultSize, async {
            bounded_result_size(&result, maximum_bytes)
        })
        .await?;
        // The wire receives at most one bounded scalar JSON row at a time.
        // Both LIMIT and the payload check are service-owned numeric values.
        let (bounded, offset) = bounded_statement(&query, request);
        sent.offset += offset;
        phase(
            TracePhase::ResultPlan,
            prefer_result_joins(transaction, checked),
        )
        .await?;
        phase(
            TracePhase::Result,
            fetch_result(
                transaction,
                bounded,
                arguments,
                request,
                &sent,
                &mut result,
                bytes,
            ),
        )
        .await?;
        phase(TracePhase::Cleanup, session.finish()).await?;
        Ok(result)
    }
}

fn check_request(
    request: &Query,
    nodes: &[String],
    allowed_nodes: &[String],
) -> Result<CheckedQuery, AppError> {
    request.validate()?;
    if nodes.len() > 1024 || nodes.iter().any(|node| !allowed_nodes.contains(node)) {
        return Err(AppError::usage(
            "analytical machine selection is unavailable",
        ));
    }
    parameters::check(request)
}

fn scoped_statement(checked: &CheckedQuery) -> (String, usize) {
    let opening = format!("{SCOPE}{TOOLS} SELECT * FROM (");
    (
        format!("{opening}{}) mash_query_answer", checked.sql),
        opening.chars().count(),
    )
}

fn bounded_statement(query: &str, request: &Query) -> (String, usize) {
    let maximum_bytes = request.limits.max_bytes;
    let opening = format!(
        "SELECT CASE WHEN octet_length(row_to_json(mash_query_result)::text)<={maximum_bytes} THEN row_to_json(mash_query_result)::text END FROM ("
    );
    (
        format!(
            "{opening}{query}) mash_query_result LIMIT {}",
            request.limits.max_rows + 1
        ),
        opening.chars().count(),
    )
}

fn bounded_result_size(result: &ResultSet, maximum_bytes: usize) -> Result<usize, AppError> {
    let bytes = serde_json::to_vec(result)
        .map_err(|_| AppError::internal("analytical result could not be encoded"))?
        .len();
    if bytes > maximum_bytes {
        return Err(AppError::usage(format!(
            "the result's columns and sources alone exceed its {maximum_bytes}-byte limit; select fewer columns or allow more bytes (up to 16000000)"
        )));
    }
    Ok(bytes)
}

async fn fetch_result(
    transaction: &mut PgConnection,
    bounded: String,
    arguments: PgArguments,
    request: &Query,
    sent: &failure::Sent<'_>,
    result: &mut ResultSet,
    mut bytes: usize,
) -> Result<(), AppError> {
    let mut stream = sqlx::query_with(AssertSqlSafe(bounded), arguments).fetch(transaction);
    while let Some(row) = stream
        .try_next()
        .await
        .map_err(|error| failure::explain(error, sent))?
    {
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
        if result.rows.len() >= request.limits.max_rows as usize
            || bytes + size > request.limits.max_bytes as usize
        {
            result.truncated = true;
            break;
        }
        bytes += size;
        result.rows.push(row);
    }
    Ok(())
}

async fn prefer_result_joins(
    transaction: &mut sqlx::PgConnection,
    checked: &super::sql::CheckedQuery,
) -> Result<(), AppError> {
    let joins_chats = checked.tables.contains("chats");
    let note_citations = joins_chats
        && checked.tables.contains("messages")
        && ["chapter_notes", "annotation_facts"]
            .iter()
            .any(|table| checked.tables.contains(*table));
    let project_tool_outcomes = joins_chats && checked.uses_tool_calls;
    if note_citations
        || project_tool_outcomes
        || ["sessions", "activity_spans", "coverage"]
            .iter()
            .any(|table| checked.tables.contains(*table))
    {
        // Scoped chats are estimated at a few rows, so nested loops compare
        // each stored session or tool outcome with every chat. Note citations
        // have the same underestimate: one estimated note row repeatedly
        // scans the message side (#447). Prefer a batched join within this
        // transaction's existing bounds; simple note reads retain their plan.
        sqlx::query("SELECT set_config('enable_nestloop','off',true)")
            .execute(&mut *transaction)
            .await
            .map_err(database)?;
    }
    if note_citations || checked.uses_tool_calls {
        // Scoped endpoint estimates can be far below their columnar row counts.
        // Avoid wide merge sorts over the endpoint or cited-message side.
        sqlx::query("SELECT set_config('enable_mergejoin','off',true)")
            .execute(&mut *transaction)
            .await
            .map_err(database)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use crate::history::analytics::{Scalar, sql::CheckedQuery, tests};

    #[tokio::test]
    #[ignore = "requires disposable PostgreSQL via MASH_TEST_POSTGRES_URL"]
    async fn postgres_analytics_note_join_plan_preference_is_transaction_local() {
        let (store, identity) = tests::fixture().await;
        let nodes = [identity.node_id.clone()];
        let context = serde_json::json!({"nodes": nodes});
        let request = tests::query("SELECT 1");
        for (tables, expected) in [
            (vec!["chapter_notes"], "on"),
            (vec!["chapter_notes", "messages"], "on"),
            (vec!["chapter_notes", "messages", "chats"], "off"),
            (vec!["annotation_facts", "messages", "chats"], "off"),
            (vec!["tool_calls", "chats"], "off"),
            (vec!["messages", "chats"], "on"),
            (vec!["chapter_notes", "messages", "chats"], "off"),
            (vec!["chapter_notes"], "on"),
        ] {
            // The public allowlist still rejects current_setting. Inspect the
            // real executor's transaction-local policy through trusted SQL,
            // then ensure another query on the reader pool sees its default.
            let checked = CheckedQuery {
                sql: "SELECT current_setting('enable_nestloop') AS nested_loop,
                             current_setting('enable_mergejoin') AS merge_join"
                    .into(),
                parameters: Vec::new(),
                uses_tool_calls: tables.contains(&"tool_calls"),
                ctes: std::collections::BTreeMap::new(),
                tables: tables.into_iter().map(str::to_owned).collect(),
            };
            let result = store
                .execute_analysis(
                    &identity.group_id,
                    &nodes,
                    &context,
                    &request,
                    &checked,
                    true,
                )
                .await
                .unwrap();
            assert_eq!(
                result.rows,
                vec![vec![
                    Scalar::Text(expected.into()),
                    Scalar::Text(expected.into())
                ]]
            );
        }
        store.retire(&identity).await.unwrap();
    }

    #[tokio::test]
    #[ignore = "requires disposable PostgreSQL via MASH_TEST_POSTGRES_URL"]
    async fn postgres_analytics_tool_plan_preference_is_transaction_local() {
        let (store, identity) = tests::fixture().await;
        let nodes = [identity.node_id.clone()];
        let context = serde_json::json!({"nodes": nodes});
        let request = tests::query("SELECT 1");
        for (uses_tool_calls, expected) in [(false, "on"), (true, "off"), (false, "on")] {
            // Inspect the executor's setting with trusted test-only SQL. External
            // queries still pass the ordinary function and relation allowlist.
            let checked = CheckedQuery {
                sql: "SELECT current_setting('enable_mergejoin') AS setting".into(),
                parameters: Vec::new(),
                uses_tool_calls,
                ctes: std::collections::BTreeMap::new(),
                tables: std::collections::BTreeSet::new(),
            };
            let result = store
                .execute_analysis(
                    &identity.group_id,
                    &nodes,
                    &context,
                    &request,
                    &checked,
                    true,
                )
                .await
                .unwrap();
            assert_eq!(result.rows, vec![vec![Scalar::Text(expected.into())]]);
        }
        store.retire(&identity).await.unwrap();
    }
}
