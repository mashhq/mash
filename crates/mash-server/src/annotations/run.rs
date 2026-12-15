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
//! the monthly limit until the chat is done, so chats in flight never pass
//! it together. Cancelling admits no more chats; those in flight finish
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

/// What every chat of a run shares.
pub(crate) struct Shared {
    pub(crate) app: App,
    pub(crate) identity: Identity,
    pub(crate) service: Service,
    pub(crate) active: Active,
    pub(crate) prompt: String,
    /// The monthly limit, and what the group spent this month before.
    limit: Option<u64>,
    month_used: u64,
    /// Tokens held back for chats in flight.
    reserved: std::sync::Mutex<u64>,
    /// Why the run stops admitting chats, once it does.
    stopped: std::sync::Mutex<Option<String>>,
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
            .limit
            .is_some_and(|limit| self.month_used + spent >= limit)
        {
            self.stop("The group's monthly token limit was reached.".to_owned());
            return false;
        }
        true
    }

    pub(crate) fn stop(&self, reason: String) {
        if let Ok(mut stopped) = self.stopped.lock()
            && stopped.is_none()
        {
            *stopped = Some(reason);
        }
    }

    fn stop_reason(&self) -> Option<String> {
        self.stopped.lock().ok().and_then(|stopped| stopped.clone())
    }

    /// Hold back `cost` tokens for a chat about to be sent, unless that
    /// would pass the monthly limit with what was spent and is held back.
    fn reserve(&self, cost: u64) -> bool {
        let Ok(mut reserved) = self.reserved.lock() else {
            return false;
        };
        if !fits(
            self.limit,
            self.month_used + spent(&self.active),
            *reserved,
            cost,
        ) {
            return false;
        }
        *reserved += cost;
        true
    }

    fn release(&self, cost: u64) {
        if let Ok(mut reserved) = self.reserved.lock() {
            *reserved = reserved.saturating_sub(cost);
        }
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

pub(crate) async fn run(
    app: App,
    identity: Identity,
    service: Service,
    planned: Planned,
    active: Active,
) {
    let limits = service.config.group(&identity.group_id).cloned();
    let concurrency = limits.as_ref().map_or(1, |group| group.concurrency.max(1));
    let shared = Arc::new(Shared {
        limit: limits.and_then(|group| group.monthly_token_limit),
        month_used: planned.estimate.month_used,
        prompt: writer::prompt_digest(),
        app,
        identity,
        service,
        active,
        reserved: std::sync::Mutex::new(0),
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
        if !shared.reserve(cost) {
            shared.stop("The group's monthly token limit would be passed.".to_owned());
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
    let stopped = shared.stop_reason();
    let cancelled = shared.active.cancel.load(Ordering::SeqCst);
    let pricing = shared.service.pricing;
    shared.record(|run| {
        run.state = if stopped.is_some() {
            RunState::Stopped
        } else if cancelled {
            RunState::Cancelled
        } else {
            RunState::Finished
        };
        run.message = stopped;
        run.finished_at = Some(jiff::Timestamp::now().as_millisecond());
        run.cost_usd = pricing.map(|price| price.cost(run.input_tokens, run.output_tokens));
    });
    shared.persist().await;
    super::finished(&shared.app, &shared.identity.group_id);
}

/// Send one chat through both passes and count what it came to.
async fn one(shared: &Shared, chat: &ChatRef) {
    match chat::annotate(shared, chat).await {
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
                shared.stop(format!(
                    "{FAILURES_IN_A_ROW} chats in a row failed; the last: {reason}"
                ));
            }
        }
        Done::Stop(reason) => {
            shared.record(|run| run.failed += 1);
            shared.stop(reason);
        }
    }
    shared.persist().await;
}
