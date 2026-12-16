//! What a gateway request may spend and what it spent. Before a request is
//! sent it holds back its input (its body's characters as tokens) and the
//! reply it asks for, and is refused when the group's month, the requests
//! in flight and it would pass the group's token limit, or, where the model
//! service lists its prices, its dollar limit at the dearer of the two
//! rates. After the reply the service's own report is recorded and the
//! hold released; a reply that reports nothing is counted as its input.
use super::{Gateway, Service};
use crate::{App, AppError, Identity};
use mash_app::model::spend::{self, Spent};
use mash_app::model::{Reported, Used, pricing::Pricing};
use mash_app::model_history::{ModelRequest, RunTotals};

/// Tokens a request in flight holds back from its group's limits.
pub(super) struct Hold {
    gateway: Gateway,
    group: String,
    tokens: u64,
}

impl Drop for Hold {
    fn drop(&mut self) {
        if let Ok(mut reserved) = self.gateway.reserved.lock()
            && let Some(held) = reserved.get_mut(&self.group)
        {
            *held = held.saturating_sub(self.tokens);
            if *held == 0 {
                reserved.remove(&self.group);
            }
        }
    }
}

/// What a request is counted on before its reply: its body as input and
/// the reply it asks for.
pub(super) fn estimate(body_bytes: usize, reply_tokens: u32) -> u64 {
    spend::input_tokens(spend::count(body_bytes)) + u64::from(reply_tokens)
}

impl Gateway {
    /// Hold back `tokens` for one of `group`'s requests, unless that would
    /// pass its monthly limits with what it `spent` and what is in flight.
    pub(super) fn reserve(
        &self,
        group: &str,
        service: &Service,
        spent: RunTotals,
        pricing: Option<Pricing>,
        tokens: u64,
    ) -> Result<Hold, AppError> {
        let mut reserved = self
            .reserved
            .lock()
            .map_err(|_| AppError::internal("assistant reservations are unavailable"))?;
        let held = reserved.get(group).copied().unwrap_or(0);
        let limits = &service.limits;
        let used = spent.input_tokens + spent.output_tokens;
        if !spend::fits(limits.monthly_token_limit, used, held, tokens) {
            return Err(AppError::usage(format!(
                "This request would pass the group's monthly assistant limit of {} tokens: {used} were spent this month and {held} are held for requests in flight. Nothing was sent.",
                limits.monthly_token_limit.unwrap_or_default()
            )));
        }
        if let (Some(limit), Some(price)) = (limits.monthly_cost_limit_usd, pricing) {
            let dearer = price
                .cost(held + tokens, 0)
                .max(price.cost(0, held + tokens));
            if spent.cost_usd.unwrap_or(0.0) + dearer > limit {
                return Err(AppError::usage(format!(
                    "This request could pass the group's monthly assistant limit of ${limit:.2} at the model's listed prices. Nothing was sent."
                )));
            }
        }
        *reserved.entry(group.to_owned()).or_default() += tokens;
        Ok(Hold {
            gateway: self.clone(),
            group: group.to_owned(),
            tokens,
        })
    }
}

/// One forwarded request's spend, recorded when its reply ends.
pub(super) struct Ledger {
    pub(super) app: App,
    pub(super) identity: Identity,
    pub(super) service: Service,
    pub(super) model: String,
    /// The request's input as tokens, counted when its reply reports none.
    pub(super) input: u64,
    pub(super) hold: Hold,
    pub(super) permit: tokio::sync::OwnedSemaphorePermit,
}

impl Ledger {
    /// Record what the reply reported, then free the request's hold and its
    /// place in flight.
    pub(super) async fn record(self, reported: Option<Reported>) {
        let reported = reported.unwrap_or(Reported {
            input_tokens: Some(self.input),
            output_tokens: Some(0),
            ..Reported::default()
        });
        let spent = Spent::of(&Used {
            input_tokens: reported.input_tokens.or(Some(self.input)),
            output_tokens: reported.output_tokens,
            accounting: reported.accounting,
        });
        let pricing = if spent.uncharged_requests > 0 {
            let config = &self.service.config;
            mash_app::model::pricing::cached(&config.base_url, &self.service.token, &self.model)
                .await
        } else {
            None
        };
        let (cost_usd, cost_estimated) = spent.cost(pricing);
        let row = ModelRequest {
            model: &self.model,
            input_tokens: spent.input_tokens,
            cached_input_tokens: spent.cached_input_tokens,
            output_tokens: spent.output_tokens,
            reasoning_tokens: spent.reasoning_tokens,
            charged_cost_usd: spent.charged(),
            cost_usd,
            cost_estimated,
        };
        let written = self
            .app
            .store
            .history()
            .record_model_request(&self.identity, &row)
            .await;
        tracing::info!(
            group = %self.identity.group_id,
            input_tokens = row.input_tokens,
            cached_input_tokens = row.cached_input_tokens,
            output_tokens = row.output_tokens,
            recorded = written.is_ok(),
            "assistant request spent"
        );
        drop(self.hold);
        drop(self.permit);
    }
}
