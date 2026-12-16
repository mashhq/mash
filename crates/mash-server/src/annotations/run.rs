//! One run: the planned chats sent a few at a time (the group's
//! `concurrency`), each through both passes (`chat`), until every chat is
//! done, the person cancels, a limit would be passed or the model service
//! refuses every request alike.
//!
//! A chat's own failure (a reply that failed Mash's checks after its
//! correction, a reply cut short, no answer in time, a database read or
//! write that failed) is recorded as that chat's and the run goes on; a run
//! stops for the service alone: a refused key, missing credit, a request the
//! service does not take, a limit on requests, or five chats in a row
//! failing. Nothing is retried by itself: a chat that failed shows as
//! failed before in the next estimate, for a run the person starts.
//!
//! Every request, a chapter's note, a chat's pass or a topic's, is held to
//! the run's limits on its meter before it is sent (`Budget::meter`): the
//! group's monthly tokens, or for background work the tightest of its daily
//! and monthly tokens and its dollar limits, and for a run the person
//! started the estimate they approved with its margin, in tokens and, where
//! it had a price, in dollars. A request goes only when what was spent,
//! what requests in flight hold and its own worst case (its input and its
//! whole reply allowance) stay within them; the first that would not stops
//! the run, naming the limit. Background work also marks each
//! chat while it is sent, so a chat the service stopped in the middle of is
//! recorded as failed instead of sent again (`recover_sending`). Cancelling
//! admits no more chats; those in flight finish their current request and
//! keep what passed. Progress is written in the order it happens, one write
//! at a time.
use super::{Active, Service, plan::Planned, writer};
use crate::{App, Identity};
use mash_app::model::Endpoint;
use mash_app::model::spend::Meter;
use mash_app::shared::protocol::annotations::{ChatRef, Run, RunState};
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};

mod budget;
mod chat;
pub(crate) use budget::{Approved, Budget};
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

/// What every chat of a run shares.
pub(crate) struct Shared {
    pub(crate) app: App,
    pub(crate) identity: Identity,
    pub(crate) service: Service,
    pub(crate) active: Active,
    pub(crate) prompt: String,
    /// What the run may spend.
    budget: Budget,
    /// Its requests held to those limits, and what they spent.
    meter: Meter,
    /// Why the run stops admitting chats, once it does.
    stopped: std::sync::Mutex<Option<Stopped>>,
    failures: AtomicU32,
    /// Progress is written one write at a time, in the order it happens.
    persisting: tokio::sync::Mutex<()>,
}

impl Shared {
    /// Where the run's requests go and what they may spend.
    pub(crate) fn to(&self) -> writer::To<'_> {
        let config = &self.service.config;
        writer::To {
            endpoint: Endpoint {
                base_url: &config.base_url,
                token: &self.service.token,
                model: &config.model,
                reasoning: self.service.reasoning(),
            },
            meter: Some(&self.meter),
            max_reply_tokens: config.max_reply_tokens,
            reasoning_headroom: self.service.reasoning_headroom(),
        }
    }

    /// Whether more requests may be sent: no limit refused one, and the run
    /// is neither stopped nor cancelled.
    pub(crate) fn sending(&self) -> bool {
        if let Some(refusal) = self.meter.refused() {
            let (said, over_estimate) = self.budget.said(&refusal);
            if over_estimate {
                self.record(|run| run.over_estimate = true);
            }
            self.stop(Stopped::Limit(said));
            return false;
        }
        !self.active.cancel.load(Ordering::SeqCst) && self.stop_reason().is_none()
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

    /// Record what the run's requests spent, from its meter: their tokens,
    /// what the service charged, and the listed-price estimate for any
    /// request whose charge it did not report, marked estimated where any
    /// is. Called after every request, a failed one included.
    pub(crate) fn count(&self) {
        let total = self.meter.spent();
        let (cost_usd, estimated) = self.meter.cost();
        self.record(|run| {
            run.input_tokens = total.input_tokens;
            run.output_tokens = total.output_tokens;
            run.requests = total.requests;
            run.reasoning_tokens = total.reasoning_tokens;
            run.charged_cost_usd = total.charged();
            run.cost_estimated = estimated;
            run.cost_usd = cost_usd;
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

fn snapshot(active: &Active) -> Run {
    match active.run.lock() {
        Ok(run) => run.clone(),
        Err(poisoned) => poisoned.into_inner().clone(),
    }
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
    let meter = budget.meter(service.pricing);
    let shared = Arc::new(Shared {
        budget,
        meter,
        prompt: writer::prompt_digest(),
        app,
        identity,
        service,
        active,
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
        let shared = shared.clone();
        tasks.spawn(async move {
            one(&shared, &chat).await;
            drop(permit);
        });
    }
    while tasks.join_next().await.is_some() {}
    // The chats' topic phrases are placed, and the topics built again when
    // they drifted, with what the run has left to spend.
    let topics = crate::topics::update::update(&shared, rebuild_topics).await;
    shared.record(|run| run.topics_message = topics.message);
    // A limit that refused a request stops the run, cancelled or not.
    shared.sending();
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
