//! One run: the planned chats sent a few at a time (the group's
//! `concurrency`), each through both passes (`chat`), until every chat is
//! done, the person cancels, the group's monthly limit would be passed or
//! the model service refuses every request alike.
//!
//! A chat's own failure (a reply that failed Mash's checks after its
//! correction, a reply cut short, no answer in time, a database read or
//! write that failed) is recorded as that chat's and the run goes on; a run
//! stops for the service alone: a refused key, missing credit, a request the
//! service does not take, a limit on requests, or five chats in a row
//! failing. Nothing is retried by itself: a chat that failed shows as
//! failed before in the next estimate, for a run the person starts.
//!
//! Before a chat is admitted the run holds back its estimated tokens from
//! its budget (the group's monthly limit, or for background work the
//! tightest of its daily and monthly limits) until the chat is done, so
//! chats in flight never pass it together. Background work also marks each
//! chat while it is sent, so a chat the service stopped in the middle of is
//! recorded as failed instead of sent again (`recover_sending`). Cancelling admits no more chats; those in flight finish
//! their current request and keep what passed. Progress is written in the
//! order it happens, one write at a time.
use super::{Active, Service, plan::Planned, writer};
use crate::{App, Identity};
use mash_app::model::Endpoint;
use mash_app::shared::protocol::annotations::{ChatRef, Run, RunState};
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};

mod chat;
#[cfg(test)]
mod tests;
use chat::Done;

/// Chats in a row whose failure stops a run.
const FAILURES_IN_A_ROW: u32 = 5;

/// Why a run stopped admitting chats before it sent them all.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Stopped {
    /// A spend limit was reached or would be passed.
    Limit(String),
    /// The model service refused in a way every request would meet, or
    /// several chats in a row failed.
    Service(String),
}

impl Stopped {
    fn reason(&self) -> &str {
        match self {
            Self::Limit(reason) | Self::Service(reason) => reason,
        }
    }
}

/// What a run may spend: tokens up to `limit` beyond `used`, and what to
/// say once that is reached.
#[derive(Debug, Clone)]
pub(crate) struct Budget {
    pub(crate) limit: Option<u64>,
    pub(crate) used: u64,
    pub(crate) reached: String,
    /// A chat estimated above this is never sent by this run but recorded
    /// as excluded with why: no budget it is given would ever fit it.
    pub(crate) largest: Option<u64>,
    /// Background work: each chat is marked while it is being sent, so a
    /// chat the service stopped in the middle of is never sent again by
    /// itself.
    pub(crate) background: bool,
    /// Dollars the run may spend, and the limit that sets it, when one does:
    /// counted from what the service charged, else from listed prices.
    pub(crate) cost_limit: Option<(f64, String)>,
    /// What the person approved, for a run they or their agent started: the
    /// estimate's tokens and dollars with the group's margin, and the margin.
    pub(crate) approved: Option<Approved>,
}

/// An estimate as approved, with its margin added.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Approved {
    pub(crate) tokens: u64,
    pub(crate) cost_usd: Option<f64>,
    pub(crate) margin_percent: u32,
}

impl Approved {
    /// The estimate's tokens and dollars, `margin_percent` more.
    pub(crate) fn of(tokens: u64, cost_usd: Option<f64>, margin_percent: u32) -> Self {
        let factor = 1.0 + f64::from(margin_percent) / 100.0;
        Self {
            tokens: tokens.saturating_add(tokens.saturating_mul(u64::from(margin_percent)) / 100),
            cost_usd: cost_usd.map(|cost| cost * factor),
            margin_percent,
        }
    }
}

impl Budget {
    /// A run the person or their agent asked for: the group's monthly limit,
    /// and the estimate they approved with its margin.
    pub(crate) fn monthly(limit: Option<u64>, used: u64, approved: Approved) -> Self {
        Self {
            limit,
            used,
            reached: "The group's monthly token limit".to_owned(),
            largest: None,
            background: false,
            cost_limit: None,
            approved: Some(approved),
        }
    }
}

/// What every chat of a run shares.
pub(crate) struct Shared {
    pub(crate) app: App,
    pub(crate) identity: Identity,
    pub(crate) service: Service,
    pub(crate) active: Active,
    pub(crate) prompt: String,
    /// What the run may spend.
    budget: Budget,
    /// Tokens held back for chats in flight.
    reserved: std::sync::Mutex<u64>,
    /// Requests and tokens whose cost the service did not report, priced
    /// from its listing.
    uncharged: std::sync::Mutex<(u64, u64, u64)>,
    /// Why the run stops admitting chats, once it does.
    stopped: std::sync::Mutex<Option<Stopped>>,
    failures: AtomicU32,
    /// Progress is written one write at a time, in the order it happens.
    persisting: tokio::sync::Mutex<()>,
}

impl Shared {
    pub(crate) fn endpoint(&self) -> Endpoint<'_> {
        Endpoint {
            base_url: &self.service.config.base_url,
            token: &self.service.token,
            model: &self.service.config.model,
            reasoning_effort: self.service.config.reasoning_effort,
        }
    }

    /// Whether more requests may be sent: not cancelled, not stopped, and
    /// the month's spend still under its limit.
    pub(crate) fn sending(&self) -> bool {
        if self.active.cancel.load(Ordering::SeqCst) || self.stop_reason().is_some() {
            return false;
        }
        let spent = spent(&self.active);
        if self
            .budget
            .limit
            .is_some_and(|limit| self.budget.used + spent >= limit)
        {
            self.stop(Stopped::Limit(format!(
                "{} was reached.",
                self.budget.reached
            )));
            return false;
        }
        if let Some((limit, what)) = &self.budget.cost_limit
            && snapshot(&self.active).cost_usd.unwrap_or(0.0) >= *limit
        {
            self.stop(Stopped::Limit(format!("{what} was reached.")));
            return false;
        }
        if let Some(approved) = self.budget.approved {
            let run = snapshot(&self.active);
            if spent >= approved.tokens
                || approved
                    .cost_usd
                    .is_some_and(|limit| run.cost_usd.unwrap_or(0.0) >= limit)
            {
                self.over_estimate(approved);
                return false;
            }
        }
        true
    }

    /// Stop at what the person approved: the replies ran longer than
    /// estimated. What was written is kept; a new estimate covers the rest.
    fn over_estimate(&self, approved: Approved) {
        self.record(|run| run.over_estimate = true);
        self.stop(Stopped::Limit(format!(
            "This run reached what you approved: its estimate of {} tokens plus {}%, as replies ran longer than estimated. What it wrote is kept; estimate again to annotate the rest.",
            approved.tokens * 100 / (100 + u64::from(approved.margin_percent)),
            approved.margin_percent
        )));
    }

    pub(crate) fn stop(&self, reason: Stopped) {
        if let Ok(mut stopped) = self.stopped.lock()
            && stopped.is_none()
        {
            *stopped = Some(reason);
        }
    }

    fn stop_reason(&self) -> Option<Stopped> {
        self.stopped.lock().ok().and_then(|stopped| stopped.clone())
    }

    /// Hold back `cost` tokens for a chat about to be sent, unless that
    /// would pass the monthly limit with what was spent and is held back.
    fn reserve(&self, cost: u64) -> bool {
        let Ok(mut reserved) = self.reserved.lock() else {
            return false;
        };
        if !fits(
            self.budget.limit,
            self.budget.used + spent(&self.active),
            *reserved,
            cost,
        ) {
            return false;
        }
        if let Some(approved) = self.budget.approved
            && !fits(Some(approved.tokens), spent(&self.active), *reserved, cost)
        {
            self.over_estimate(approved);
            return false;
        }
        // The chats in flight and this one, at the dearer listed price, stay
        // within a dollar limit too, where prices are listed.
        if let (Some((limit, _)), Some(price)) = (&self.budget.cost_limit, self.service.pricing) {
            let held = price
                .cost(*reserved + cost, 0)
                .max(price.cost(0, *reserved + cost));
            if snapshot(&self.active).cost_usd.unwrap_or(0.0) + held > *limit {
                return false;
            }
        }
        *reserved += cost;
        true
    }

    fn release(&self, cost: u64) {
        if let Ok(mut reserved) = self.reserved.lock() {
            *reserved = reserved.saturating_sub(cost);
        }
    }

    /// Count what one pass spent: its tokens, what the service charged, and
    /// the listed-price estimate for any request whose charge it did not
    /// report. The run's cost is the sum, marked estimated where any is.
    pub(crate) fn spend(&self, input: Option<u64>, output: Option<u64>, spent: writer::Spent) {
        let uncharged = self.uncharged.lock().map_or((0, 0, 0), |mut uncharged| {
            uncharged.0 += spent.uncharged_requests;
            uncharged.1 += spent.uncharged_input;
            uncharged.2 += spent.uncharged_output;
            *uncharged
        });
        let pricing = self.service.pricing;
        self.record(|run| {
            run.input_tokens += input.unwrap_or(0);
            run.output_tokens += output.unwrap_or(0);
            run.requests += spent.requests;
            run.reasoning_tokens += spent.reasoning_tokens;
            if spent.requests > spent.uncharged_requests {
                run.charged_cost_usd =
                    Some(run.charged_cost_usd.unwrap_or(0.0) + spent.charged_usd);
            }
            let estimated = pricing.map(|price| price.cost(uncharged.1, uncharged.2));
            run.cost_estimated = uncharged.0 > 0;
            run.cost_usd = match estimated.filter(|_| uncharged.0 > 0) {
                Some(estimated) => Some(run.charged_cost_usd.unwrap_or(0.0) + estimated),
                None => run.charged_cost_usd,
            };
        });
    }

    pub(crate) fn record(&self, change: impl FnOnce(&mut Run)) {
        if let Ok(mut run) = self.active.run.lock() {
            change(&mut run);
        }
    }

    /// Write the run as it stands now. Writes happen one at a time, each of
    /// the run as it is when it is written, so a later one never loses to an
    /// earlier one.
    pub(crate) async fn persist(&self) {
        let _turn = self.persisting.lock().await;
        let run = snapshot(&self.active);
        if let Err(error) = self
            .app
            .store
            .history()
            .update_annotation_run(&self.identity.group_id, &run)
            .await
        {
            tracing::warn!(error = %error.error.message, "annotation run progress was not recorded");
        }
    }
}

/// Whether a chat estimated at `cost` tokens may be sent: what the month
/// spent so far, what chats in flight hold back and its own cost stay
/// within the limit.
fn fits(limit: Option<u64>, spent: u64, reserved: u64, cost: u64) -> bool {
    limit.is_none_or(|limit| spent + reserved + cost <= limit)
}

fn snapshot(active: &Active) -> Run {
    match active.run.lock() {
        Ok(run) => run.clone(),
        Err(poisoned) => poisoned.into_inner().clone(),
    }
}

fn spent(active: &Active) -> u64 {
    let run = snapshot(active);
    run.input_tokens + run.output_tokens
}

/// Send the planned chats; answers why the run stopped early, if it did.
pub(crate) async fn run(
    app: App,
    identity: Identity,
    service: Service,
    planned: Planned,
    active: Active,
    budget: Budget,
) -> Option<Stopped> {
    let rebuild_topics = planned.rebuild_topics;
    let limits = service.config.group(&identity.group_id).cloned();
    let concurrency = limits.as_ref().map_or(1, |group| group.concurrency.max(1));
    let shared = Arc::new(Shared {
        budget,
        prompt: writer::prompt_digest(),
        app,
        identity,
        service,
        active,
        reserved: std::sync::Mutex::new(0),
        uncharged: std::sync::Mutex::new((0, 0, 0)),
        stopped: std::sync::Mutex::new(None),
        failures: AtomicU32::new(0),
        persisting: tokio::sync::Mutex::new(()),
    });
    for (chat, reason) in &planned.exclude {
        if shared.active.cancel.load(Ordering::SeqCst) {
            break;
        }
        if let Ok(Done::Kept(_)) = chat::exclude(&shared, chat, reason).await {
            shared.record(|run| run.excluded += 1);
        }
    }
    let permits = Arc::new(tokio::sync::Semaphore::new(
        usize::try_from(concurrency).unwrap_or(1),
    ));
    let mut tasks = tokio::task::JoinSet::new();
    for chat in planned.send {
        let Ok(permit) = permits.clone().acquire_owned().await else {
            break;
        };
        if !shared.sending() {
            break;
        }
        let cost = planned.costs.get(&chat).copied().unwrap_or(0);
        if shared.budget.largest.is_some_and(|largest| cost > largest) {
            let reason = format!(
                "Estimated at {cost} tokens, more than background annotation may spend in a day; annotate it from its chat instead."
            );
            if let Ok(Done::Kept(_)) = chat::exclude(&shared, &chat, &reason).await {
                shared.record(|run| run.excluded += 1);
            }
            continue;
        }
        if !shared.reserve(cost) {
            shared.stop(Stopped::Limit(format!(
                "{} would be passed.",
                shared.budget.reached
            )));
            break;
        }
        let shared = shared.clone();
        tasks.spawn(async move {
            one(&shared, &chat).await;
            shared.release(cost);
            drop(permit);
        });
    }
    while tasks.join_next().await.is_some() {}
    // The chats' topic phrases are placed, and the topics built again when
    // they drifted, with what the run has left to spend.
    let topics = crate::topics::update::update(&shared, rebuild_topics).await;
    shared.record(|run| run.topics_message = topics.message);
    let stopped = shared.stop_reason();
    let cancelled = shared.active.cancel.load(Ordering::SeqCst);
    shared.record(|run| {
        run.state = if stopped.is_some() {
            RunState::Stopped
        } else if cancelled {
            RunState::Cancelled
        } else {
            RunState::Finished
        };
        run.message = stopped.as_ref().map(|stopped| stopped.reason().to_owned());
        run.finished_at = Some(jiff::Timestamp::now().as_millisecond());
    });
    shared.persist().await;
    super::finished(&shared.app, &shared.identity.group_id);
    stopped
}

/// Send one chat through both passes and count what it came to. Background
/// work marks the chat while it is sent.
async fn one(shared: &Shared, chat: &ChatRef) {
    let history = shared.app.store.history();
    if shared.budget.background {
        let marked = history
            .mark_sending(
                &shared.identity.group_id,
                chat,
                writer::VERSION,
                &shared.service.config.model,
                &shared.prompt,
                &shared.active.id,
            )
            .await;
        if !matches!(marked, Ok(true)) {
            return;
        }
    }
    let done = chat::annotate(shared, chat).await;
    if shared.budget.background
        && let Err(error) = history.clear_sending(&shared.identity.group_id, chat).await
    {
        tracing::warn!(error = %error.error.message, "a background chat's mark was not cleared");
    }
    match done {
        Done::Kept(state) => {
            shared.failures.store(0, Ordering::SeqCst);
            shared.record(|run| match state {
                mash_app::shared::protocol::annotations::State::Excluded => run.excluded += 1,
                _ => run.done += 1,
            });
        }
        Done::Skipped => {}
        Done::Failed(reason) => {
            shared.record(|run| run.failed += 1);
            if shared.failures.fetch_add(1, Ordering::SeqCst) + 1 >= FAILURES_IN_A_ROW {
                shared.stop(Stopped::Service(format!(
                    "{FAILURES_IN_A_ROW} chats in a row failed; the last: {reason}"
                )));
            }
        }
        Done::Stop(reason) => {
            shared.record(|run| run.failed += 1);
            shared.stop(Stopped::Service(reason));
        }
    }
    shared.persist().await;
}
