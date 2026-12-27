//! The model requests the service's gateway forwarded: per request, the
//! machine that sent it, the model, and the tokens and cost the model
//! service reported; never the request's text. A group's monthly spend is
//! their sum since the start of the calendar month (UTC).
use super::{HistoryStore, database};
use crate::AppError;
use crate::shared::server::Identity;

/// One forwarded request, as the service reported it.
#[derive(Debug, Clone, PartialEq)]
pub struct ModelRequest<'a> {
    pub model: &'a str,
    pub input_tokens: u64,
    /// Of `input_tokens`, those the service read from its prompt cache.
    pub cached_input_tokens: u64,
    pub output_tokens: u64,
    pub reasoning_tokens: u64,
    /// What the service said it charged.
    pub charged_cost_usd: Option<f64>,
    /// The charge, else the tokens at listed prices.
    pub cost_usd: Option<f64>,
    /// Whether `cost_usd` is an estimate, or unknown.
    pub cost_estimated: bool,
}

/// What a set of model runs spent: tokens in and out, and the cost where
/// the service reported it, else estimated from its listed prices.
#[derive(Debug, Default, Clone, Copy, PartialEq)]
pub struct RunTotals {
    pub input_tokens: u64,
    pub output_tokens: u64,
    /// Dollars: charged where the service reported it, else estimated from
    /// its listed prices.
    pub cost_usd: Option<f64>,
    /// Whether any of it is an estimate.
    pub cost_estimated: bool,
}

/// What a group's forwarded requests spent this month.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct ModelSpend {
    pub totals: RunTotals,
    /// Of `totals.input_tokens`, those the service read from its prompt cache.
    pub cached_input_tokens: u64,
}

fn signed(value: u64) -> i64 {
    i64::try_from(value).unwrap_or(i64::MAX)
}

fn unsigned(value: i64) -> u64 {
    u64::try_from(value).unwrap_or(0)
}

impl HistoryStore {
    /// Record one forwarded request of `identity`'s.
    pub async fn record_model_request(
        &self,
        identity: &Identity,
        request: &ModelRequest<'_>,
    ) -> Result<(), AppError> {
        let cost = |value: Option<f64>| value.filter(|cost| cost.is_finite() && *cost >= 0.0);
        sqlx::query(
            "INSERT INTO mash.model_requests(group_id,node_id,at,model,input_tokens,
                 cached_input_tokens,output_tokens,reasoning_tokens,charged_cost_usd,cost_usd,
                 cost_estimated)
             VALUES($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11)",
        )
        .bind(&identity.group_id)
        .bind(&identity.node_id)
        .bind(jiff::Timestamp::now().as_millisecond())
        .bind(request.model)
        .bind(signed(request.input_tokens))
        .bind(signed(
            request.cached_input_tokens.min(request.input_tokens),
        ))
        .bind(signed(request.output_tokens))
        .bind(signed(request.reasoning_tokens))
        .bind(cost(request.charged_cost_usd))
        .bind(cost(request.cost_usd))
        .bind(request.cost_estimated)
        .execute(&self.pool)
        .await
        .map_err(database)?;
        Ok(())
    }

    /// What the group's forwarded requests spent this calendar month (UTC).
    pub async fn model_spend(&self, group: &str) -> Result<ModelSpend, AppError> {
        let (input, cached, output, cost, estimated): (i64, i64, i64, Option<f64>, bool) =
            sqlx::query_as(
            "SELECT coalesce(sum(input_tokens),0)::bigint,
                    coalesce(sum(cached_input_tokens),0)::bigint,
                    coalesce(sum(output_tokens),0)::bigint,
                    sum(cost_usd),
                    coalesce(bool_or(cost_estimated) FILTER (WHERE input_tokens+output_tokens>0),false)
             FROM mash.model_requests WHERE group_id=$1
               AND at >= (extract(epoch FROM date_trunc('month',now() AT TIME ZONE 'UTC')
                                            AT TIME ZONE 'UTC') * 1000)::bigint",
        )
        .bind(group)
        .fetch_one(&self.pool)
        .await
        .map_err(database)?;
        Ok(ModelSpend {
            totals: RunTotals {
                input_tokens: unsigned(input),
                output_tokens: unsigned(output),
                cost_usd: cost,
                cost_estimated: estimated,
            },
            cached_input_tokens: unsigned(cached),
        })
    }
}
