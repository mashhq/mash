//! A record change citing the agent's own session by `session_id`.
//!
//! The service finds the quote among that session's messages in history,
//! so the change is sent first as it is: the person's words were usually
//! indexed minutes ago. Only when the service has not got them yet does
//! this machine index, and only as the one ingestion writer, and only the
//! histories that hold the cited session (`indexing::sessions`): a whole
//! pass can take minutes, and longer after an upgrade that rereads history.
//! When another process owns the upload queue (`mash index --watch`, a
//! `mash index` a hook started, or an earlier save still indexing), that
//! process publishes the session, and the change is sent again until it
//! does. A second writer would break the queue's one-owner rule, and its
//! checkpoints advance only after the service acknowledges them, so nothing
//! here reads around it. A watcher is asked for a pass now
//! (`crate::watch::request`) rather than after its rest, which can last
//! minutes.
//!
//! Either way the save waits at most `BOUND`, which fits the tool-call
//! limits agents give an MCP call, and then answers a retryable error that
//! says why. Its own pass is not stopped there: it goes on in this process
//! and leaves the queue as a finished pass does, so asking again soon
//! finds the session published, or waits for that pass as for any other
//! owner. Were the process to end first, the queue keeps what it had
//! sealed and the next pass sends it, as after any interruption.
//!
//! Sending a refused change again is safe: a refusal commits nothing, and
//! the change keeps its operation ID.
use super::{models::IndexResponse, required_shared};
use crate::progress::{self, Phase};
use crate::records::{
    self,
    citation::{Problem, Refusal},
};
use crate::{AppError, ErrorKind, config::ResolvedConfig};
use std::collections::BTreeSet;
use std::future::Future;
use std::time::Duration;
use tokio::time::Instant;

/// How long a save waits for its session to be published, counted from the
/// service's first refusal, and how often it reports progress and, while
/// another process indexes, asks again. The whole save stays under the
/// shortest tool-call limit agents use (a minute). Public, as
/// `core::SaveBound` with `core::save_within`, only for `mash-integration`'s
/// tests, under the `test-support` feature.
#[derive(Clone, Copy)]
pub struct Bound {
    pub total: Duration,
    pub interval: Duration,
}

const BOUND: Bound = Bound {
    total: Duration::from_secs(40),
    interval: Duration::from_secs(3),
};

pub(super) async fn mutate(
    configuration: &ResolvedConfig,
    request: &records::Mutation,
) -> Result<records::Receipt, AppError> {
    mutate_within(configuration, request, BOUND).await
}

pub async fn mutate_within(
    configuration: &ResolvedConfig,
    request: &records::Mutation,
    bound: Bound,
) -> Result<records::Receipt, AppError> {
    let shared = required_shared(configuration)?;
    let send = || crate::shared::client::records::mutate(shared, request);
    let first = send().await;
    let Some(refusal) = unpublished(&first) else {
        return first;
    };
    let deadline = Instant::now() + bound.total;
    let sessions = request
        .change
        .cited_sessions()
        .into_iter()
        .map(str::to_owned)
        .collect();
    match index(configuration, sessions, deadline, bound.interval).await {
        Indexing::Ended(Ok(_)) => send().await,
        Indexing::Ended(Err(error)) if mash_protocol::delivery::queue_owned(&error) => {
            ask_watcher(configuration).await;
            wait_for_owner(refusal, deadline, bound, send).await
        }
        Indexing::Ended(Err(error)) => Err(error),
        Indexing::Continuing => Err(still_indexing(refusal, bound.total)),
    }
}

enum Indexing {
    Ended(Result<IndexResponse, AppError>),
    /// The pass had not ended by the deadline and goes on without the save.
    Continuing,
}

/// Index the histories holding `sessions` until `deadline`, reporting
/// progress every `interval`. The pass is a task of its own, so the save
/// stops waiting at the deadline without stopping it.
async fn index(
    configuration: &ResolvedConfig,
    sessions: BTreeSet<String>,
    deadline: Instant,
    interval: Duration,
) -> Indexing {
    let configuration = configuration.clone();
    let work = async move { super::indexing::sessions(&configuration, sessions).await };
    let sink = progress::current_sink();
    let mut pass = tokio::spawn(async move {
        match sink {
            Some(sink) => progress::scope(sink, work).await,
            None => work.await,
        }
    });
    let started = std::time::Instant::now();
    loop {
        let tick = deadline.min(Instant::now() + interval);
        tokio::select! {
            ended = &mut pass => {
                return Indexing::Ended(ended.unwrap_or_else(|_| {
                    Err(AppError::internal("the save's index pass stopped"))
                }));
            }
            () = tokio::time::sleep_until(tick) => {
                if tick >= deadline {
                    break;
                }
                progress::phase(Phase::Indexing, progress::milliseconds(started));
            }
        }
    }
    tokio::spawn(async move {
        if let Ok(Err(error)) = pass.await {
            tracing::warn!(error = %error.error.message, "the save's index pass failed after the save answered");
        }
    });
    Indexing::Continuing
}

/// Ask the watcher, when one leads, for a pass now. Failing to ask only
/// leaves the save to wait for the watcher's next pass.
async fn ask_watcher(configuration: &ResolvedConfig) {
    let path = configuration.path.clone();
    let asked =
        crate::blocking(move || crate::watch::request::ask(&path).map_err(crate::AppError::io))
            .await;
    if let Err(error) = asked {
        tracing::warn!(error = %error.error.message, "could not ask the watcher for a pass");
    }
}

/// Send the change again every `bound.interval` while another process owns
/// the upload queue, until the session's message is in history or the next
/// send would come after `deadline`.
pub(super) async fn wait_for_owner<F, Fut>(
    mut refusal: Refusal,
    deadline: Instant,
    bound: Bound,
    mut send: F,
) -> Result<records::Receipt, AppError>
where
    F: FnMut() -> Fut,
    Fut: Future<Output = Result<records::Receipt, AppError>>,
{
    let started = std::time::Instant::now();
    while Instant::now() + bound.interval <= deadline {
        tokio::time::sleep(bound.interval).await;
        progress::phase(Phase::WaitingForIndex, progress::milliseconds(started));
        let result = send().await;
        match unpublished(&result) {
            Some(again) => refusal = again,
            None => return result,
        }
    }
    Err(not_published(refusal, bound.total))
}

fn unpublished(result: &Result<records::Receipt, AppError>) -> Option<Refusal> {
    let error = result.as_ref().err()?;
    Refusal::read(error).filter(|refusal| refusal.unpublished())
}

fn missing(refusal: &Refusal) -> &'static str {
    match refusal.problem {
        Problem::SessionNotIndexed => "the cited session is not in history yet",
        _ => {
            "no message of the cited session in history holds the quote yet (check it is the exact words of one message)"
        }
    }
}

/// This save's own pass had not published the session by the deadline.
fn still_indexing(refusal: Refusal, waited: Duration) -> AppError {
    AppError::new(
        6,
        ErrorKind::IndexBusy,
        format!(
            "evidence {}: {}. This machine is still indexing that session after {} seconds (a long session can take minutes, more after an upgrade that rereads history); indexing goes on after this answer, so try again in a minute, or cite the message by message_id",
            refusal.item,
            missing(&refusal),
            waited.as_secs()
        ),
        true,
    )
}

/// Another process owns the upload queue and had not published the session.
fn not_published(refusal: Refusal, waited: Duration) -> AppError {
    AppError::new(
        6,
        ErrorKind::IndexBusy,
        format!(
            "evidence {}: {}. Another Mash process owns this machine's upload queue (usually `mash index --watch`, a `mash index` a hook started, or an earlier save still indexing) and had not published the session's newest messages after {} seconds; try again in a minute, or cite the message by message_id",
            refusal.item,
            missing(&refusal),
            waited.as_secs()
        ),
        true,
    )
}

#[cfg(test)]
#[path = "session_evidence_tests.rs"]
mod tests;
