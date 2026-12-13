//! A record change citing the agent's own session by `session_id`.
//!
//! The service finds the quote among that session's messages in history,
//! so the change is sent first as it is: the person's words were usually
//! indexed minutes ago. Only when the service has not got them yet does
//! this machine index, and only as the one ingestion writer: when another
//! process owns the upload queue (`mash index --watch`, or a `mash index`
//! a hook started), that process publishes the session, and the change is
//! sent again until it does or a bounded wait ends. A second writer would
//! break the queue's one-owner rule, and its checkpoints advance only after
//! the service acknowledges them, so nothing here reads around it. A
//! watcher is asked for a pass now (`crate::watch::request`) rather than
//! after its rest, which can last minutes.
//!
//! Sending a refused change again is safe: a refusal commits nothing, and
//! the change keeps its operation ID.
use super::{IndexRequest, required_shared};
use crate::records::{
    self,
    citation::{Problem, Refusal},
};
use crate::{AppError, ErrorKind, config::ResolvedConfig};
use std::future::Future;
use std::time::Duration;

/// How long and how often to ask again while another process indexes. The
/// whole wait stays under the shortest tool-call limit agents use (a minute).
#[derive(Clone, Copy)]
pub(super) struct Wait {
    pub(super) total: Duration,
    pub(super) interval: Duration,
}

const WAIT: Wait = Wait {
    total: Duration::from_secs(45),
    interval: Duration::from_secs(3),
};

pub(super) async fn mutate(
    configuration: &ResolvedConfig,
    request: &records::Mutation,
) -> Result<records::Receipt, AppError> {
    let shared = required_shared(configuration)?;
    let send = || crate::shared::client::records::mutate(shared, request);
    let first = send().await;
    let Some(refusal) = unpublished(&first) else {
        return first;
    };
    match super::indexing::run(configuration, IndexRequest::default()).await {
        Ok(_) => send().await,
        Err(error) if mash_sync::delivery::queue_owned(&error) => {
            ask_watcher(configuration).await;
            wait_for_owner(refusal, WAIT, send).await
        }
        Err(error) => Err(error),
    }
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

/// Send the change again while another process owns the upload queue,
/// until the session's message is in history or `wait` ends.
pub(super) async fn wait_for_owner<F, Fut>(
    mut refusal: Refusal,
    wait: Wait,
    mut send: F,
) -> Result<records::Receipt, AppError>
where
    F: FnMut() -> Fut,
    Fut: Future<Output = Result<records::Receipt, AppError>>,
{
    let deadline = tokio::time::Instant::now() + wait.total;
    while tokio::time::Instant::now() + wait.interval <= deadline {
        tokio::time::sleep(wait.interval).await;
        let result = send().await;
        match unpublished(&result) {
            Some(again) => refusal = again,
            None => return result,
        }
    }
    Err(not_published(refusal, wait.total))
}

fn unpublished(result: &Result<records::Receipt, AppError>) -> Option<Refusal> {
    let error = result.as_ref().err()?;
    Refusal::read(error).filter(|refusal| refusal.unpublished())
}

fn not_published(refusal: Refusal, waited: Duration) -> AppError {
    let missing = match refusal.problem {
        Problem::SessionNotIndexed => "the cited session is not in history yet",
        _ => {
            "no message of the cited session in history holds the quote yet (check it is the exact words of one message)"
        }
    };
    AppError::new(
        6,
        ErrorKind::IndexBusy,
        format!(
            "evidence {}: {missing}. Another Mash process, usually `mash index --watch`, owns this machine's upload queue and had not published the session's newest messages after {} seconds; try again in a few minutes, or cite the message by message_id",
            refusal.item,
            waited.as_secs()
        ),
        true,
    )
}

#[cfg(test)]
#[path = "session_evidence_tests.rs"]
mod tests;
