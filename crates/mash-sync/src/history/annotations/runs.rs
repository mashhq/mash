//! Annotation runs: what each run a group asked for planned, did and spent.
//! One runs at a time in a group; a run the service was stopped during is
//! marked interrupted when the next one starts or is read.
use super::super::{HistoryStore, database};
use crate::AppError;
use crate::shared::protocol::annotations::{Annotator, Run, RunState};

/// Milliseconds since the epoch.
pub fn now() -> i64 {
    jiff::Timestamp::now().as_millisecond()
}

/// A run as it is first written.
pub struct RunRow<'a> {
    pub group_id: &'a str,
    pub node_id: &'a str,
    pub requested_by: crate::shared::protocol::annotations::Requester,
    pub run: &'a Run,
    pub prompt_digest: &'a str,
    pub scope: serde_json::Value,
}

/// What a group's runs spent since a moment.
#[derive(Debug, Default, Clone, Copy, PartialEq)]
pub struct RunTotals {
    pub input_tokens: u64,
    pub output_tokens: u64,
    /// Approximate dollars, from runs whose service listed its prices.
    pub cost_usd: Option<f64>,
}

#[derive(sqlx::FromRow)]
struct Stored {
    id: String,
    state: String,
    annotator: String,
    annotator_version: i32,
    model: String,
    service: String,
    started_at: i64,
    finished_at: Option<i64>,
    chats_planned: i64,
    chats_done: i64,
    chats_failed: i64,
    chats_excluded: i64,
    estimated_input_tokens: i64,
    estimated_output_tokens: i64,
    estimated_cost_usd: Option<f64>,
    input_tokens: i64,
    output_tokens: i64,
    cost_usd: Option<f64>,
    message: Option<String>,
    chapters_planned: i64,
    chapters_done: i64,
}

fn unsigned(value: i64) -> u64 {
    u64::try_from(value).unwrap_or(0)
}

fn signed(value: u64) -> i64 {
    i64::try_from(value).unwrap_or(i64::MAX)
}

impl TryFrom<Stored> for Run {
    type Error = AppError;

    fn try_from(row: Stored) -> Result<Self, AppError> {
        Ok(Self {
            id: row.id,
            state: RunState::parse(&row.state)
                .ok_or_else(|| AppError::database_data("invalid annotation run state"))?,
            annotator: Annotator::parse(&row.annotator)
                .ok_or_else(|| AppError::database_data("invalid annotator"))?,
            annotator_version: u32::try_from(row.annotator_version).unwrap_or(0),
            model: row.model,
            service: row.service,
            started_at: row.started_at,
            finished_at: row.finished_at,
            planned: unsigned(row.chats_planned),
            done: unsigned(row.chats_done),
            failed: unsigned(row.chats_failed),
            excluded: unsigned(row.chats_excluded),
            chapters_planned: unsigned(row.chapters_planned),
            chapters_done: unsigned(row.chapters_done),
            estimated_input_tokens: unsigned(row.estimated_input_tokens),
            estimated_output_tokens: unsigned(row.estimated_output_tokens),
            estimated_cost_usd: row.estimated_cost_usd,
            input_tokens: unsigned(row.input_tokens),
            output_tokens: unsigned(row.output_tokens),
            cost_usd: row.cost_usd,
            message: row.message,
        })
    }
}

impl HistoryStore {
    /// Record a run that is starting. Any run of the group still marked
    /// running was cut off by a stopped service and is marked interrupted
    /// first, in the same transaction.
    pub async fn start_annotation_run(&self, row: RunRow<'_>) -> Result<(), AppError> {
        let mut transaction = self.pool.begin().await.map_err(database)?;
        interrupt(&mut transaction, row.group_id).await?;
        let run = row.run;
        sqlx::query(
            "INSERT INTO mash.annotation_runs(group_id,id,node_id,annotator,annotator_version,
                 prompt_digest,model,service,requested_by,scope,state,chats_planned,
                 estimated_input_tokens,estimated_output_tokens,estimated_cost_usd,started_at,
                 chapters_planned)
             VALUES($1,$2,$3,$4,$5,$6,$7,$8,$15,$9,'running',$10,$11,$12,$13,$14,$16)",
        )
        .bind(row.group_id)
        .bind(&run.id)
        .bind(row.node_id)
        .bind(run.annotator.as_str())
        .bind(i32::try_from(run.annotator_version).unwrap_or(i32::MAX))
        .bind(row.prompt_digest)
        .bind(&run.model)
        .bind(&run.service)
        .bind(sqlx::types::Json(&row.scope))
        .bind(signed(run.planned))
        .bind(signed(run.estimated_input_tokens))
        .bind(signed(run.estimated_output_tokens))
        .bind(run.estimated_cost_usd)
        .bind(run.started_at)
        .bind(row.requested_by.as_str())
        .bind(signed(run.chapters_planned))
        .execute(&mut *transaction)
        .await
        .map_err(database)?;
        transaction.commit().await.map_err(database)
    }

    /// Record how far a run got, and its end once it has one.
    pub async fn update_annotation_run(&self, group: &str, run: &Run) -> Result<(), AppError> {
        sqlx::query(
            "UPDATE mash.annotation_runs SET state=$3,chats_done=$4,chats_failed=$5,
                 chats_excluded=$6,input_tokens=$7,output_tokens=$8,cost_usd=$9,finished_at=$10,
                 message=$11,chapters_done=$12
             WHERE group_id=$1 AND id=$2",
        )
        .bind(group)
        .bind(&run.id)
        .bind(run.state.as_str())
        .bind(signed(run.done))
        .bind(signed(run.failed))
        .bind(signed(run.excluded))
        .bind(signed(run.input_tokens))
        .bind(signed(run.output_tokens))
        .bind(run.cost_usd)
        .bind(run.finished_at)
        .bind(run.message.as_deref())
        .bind(signed(run.chapters_done))
        .execute(&self.pool)
        .await
        .map_err(database)?;
        Ok(())
    }

    /// The group's latest run. One still marked running is reported as
    /// interrupted unless `running` names it: this service is not running it.
    pub async fn latest_annotation_run(
        &self,
        group: &str,
        running: Option<&str>,
    ) -> Result<Option<Run>, AppError> {
        let row: Option<Stored> = sqlx::query_as(
            "SELECT id,state,annotator,annotator_version,model,service,started_at,finished_at,
                    chats_planned,chats_done,chats_failed,chats_excluded,estimated_input_tokens,
                    estimated_output_tokens,estimated_cost_usd,input_tokens,output_tokens,cost_usd,
                    message,chapters_planned,chapters_done
             FROM mash.annotation_runs WHERE group_id=$1 ORDER BY started_at DESC,id DESC LIMIT 1",
        )
        .bind(group)
        .fetch_optional(&self.pool)
        .await
        .map_err(database)?;
        let Some(row) = row else { return Ok(None) };
        let mut run = Run::try_from(row)?;
        if run.state == RunState::Running && running != Some(run.id.as_str()) {
            run.state = RunState::Interrupted;
        }
        Ok(Some(run))
    }

    /// Tokens the group's runs started this calendar month (UTC) spent.
    pub async fn annotation_spend(&self, group: &str) -> Result<RunTotals, AppError> {
        let (input, output, cost): (i64, i64, Option<f64>) = sqlx::query_as(
            "SELECT coalesce(sum(input_tokens),0)::bigint,coalesce(sum(output_tokens),0)::bigint,
                    sum(cost_usd)
             FROM mash.annotation_runs WHERE group_id=$1
               AND started_at >= (extract(epoch FROM date_trunc('month',now() AT TIME ZONE 'UTC')
                                                    AT TIME ZONE 'UTC') * 1000)::bigint",
        )
        .bind(group)
        .fetch_one(&self.pool)
        .await
        .map_err(database)?;
        Ok(RunTotals {
            input_tokens: unsigned(input),
            output_tokens: unsigned(output),
            cost_usd: cost,
        })
    }
}

async fn interrupt(connection: &mut sqlx::PgConnection, group: &str) -> Result<(), AppError> {
    sqlx::query(
        "UPDATE mash.annotation_runs SET state='interrupted',finished_at=$2,
             message='The service stopped while this run was sending chats.'
         WHERE group_id=$1 AND state='running'",
    )
    .bind(group)
    .bind(now())
    .execute(connection)
    .await
    .map_err(database)?;
    Ok(())
}
