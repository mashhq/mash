//! Relays bounded history-service events to listening dashboards.
use super::Dash;
use crate::AppError;
use crate::config::SharedConfig;
use crate::shared::protocol::NodeChange;
use axum::extract::State;
use axum::http::{StatusCode, header};
use axum::response::sse::{Event, KeepAlive, Sse};
use axum::response::{IntoResponse, Response};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;
use tokio::sync::broadcast::error::RecvError;
use tokio::sync::{Semaphore, broadcast, watch};

/// Browser tabs that may listen at once; each holds one connection open.
const MAX_STREAMS: usize = 16;
/// Chats one event names before it says "everything" instead.
const MAX_CHATS: usize = 100;
/// Events a slow stream may leave unread before it is told to reread everything.
const BUFFER: usize = 16;

/// What changed in one machine's history since the previous event.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, schemars::JsonSchema)]
pub(super) struct Change {
    /// The source machine; none when all machines need refreshing.
    node: Option<String>,
    /// The source revision after the change.
    revision: i64,
    /// Chats that were added, removed or changed. Empty when `all` is set.
    chats: Vec<String>,
    /// Too much changed to name, or changes may have been missed: reread everything shown.
    all: bool,
    /// Whether that machine's memories may have changed.
    records: bool,
}

/// How often listener activity is checked and streams kept alive.
#[derive(Clone, Copy)]
pub(super) struct Pace {
    pub(super) idle_check: Duration,
    pub(super) heartbeat: Duration,
}

impl Default for Pace {
    fn default() -> Self {
        Self {
            idle_check: Duration::from_secs(2),
            // Well inside the idle timeout of any proxy in front of the dashboard.
            heartbeat: Duration::from_secs(15),
        }
    }
}

pub(super) struct Live {
    server: Option<SharedConfig>,
    changes: broadcast::Sender<Change>,
    streams: Arc<Semaphore>,
    /// Whether the task that relays service events is running. Held while a stream
    /// subscribes and while the task decides to stop, so neither misses the other.
    watching: Arc<Mutex<bool>>,
    closed: watch::Sender<bool>,
    pace: Pace,
}

impl Live {
    pub(super) fn new(server: Option<SharedConfig>) -> Self {
        Self::paced(server, Pace::default(), MAX_STREAMS)
    }

    pub(super) fn paced(server: Option<SharedConfig>, pace: Pace, streams: usize) -> Self {
        Self {
            server,
            changes: broadcast::Sender::new(BUFFER),
            streams: Arc::new(Semaphore::new(streams)),
            watching: Arc::new(Mutex::new(false)),
            closed: watch::Sender::new(false),
            pace,
        }
    }

    /// Ends every stream, so a stopping server is not kept open by them.
    pub(super) fn close(&self) {
        self.closed.send_replace(true);
    }

    fn subscribe(&self) -> broadcast::Receiver<Change> {
        let mut watching = self.watching.lock().unwrap_or_else(PoisonError::into_inner);
        let receiver = self.changes.subscribe();
        if let Some(server) = self.server.clone().filter(|_| !*watching) {
            *watching = true;
            tokio::spawn(watch(
                server,
                self.changes.clone(),
                self.watching.clone(),
                self.closed.subscribe(),
                self.pace.idle_check,
            ));
        }
        receiver
    }
}

/// Relays events until no stream listens or the dashboard stops.
async fn watch(
    server: SharedConfig,
    changes: broadcast::Sender<Change>,
    watching: Arc<Mutex<bool>>,
    mut closed: watch::Receiver<bool>,
    interval: Duration,
) {
    let unwanted = async {
        loop {
            tokio::select! {
                _ = closed.wait_for(|closed| *closed) => {}
                () = tokio::time::sleep(interval) => {}
            }
            let mut watching = watching.lock().unwrap_or_else(PoisonError::into_inner);
            if *closed.borrow() || changes.receiver_count() == 0 {
                *watching = false;
                return;
            }
        }
    };
    tokio::select! {
        () = relay(server, &changes) => {}
        () = unwanted => {}
    }
}

/// The longest one line of the server's stream may be: a hundred chat IDs.
const MAX_LINE: usize = 256 * 1024;

/// How long to wait before listening to the server again: 1s, doubling, at most 60s.
fn retry_delay(failures: u32) -> Duration {
    Duration::from_secs(1 << failures.saturating_sub(1).min(6)).min(Duration::from_secs(60))
}

/// Everything shown may be out of date.
fn everything() -> Change {
    Change {
        node: None,
        revision: 0,
        chats: Vec::new(),
        all: true,
        records: true,
    }
}

/// Listens to the server and passes on changes from every machine.
/// A lost connection is reopened after a growing wait, and once it is back
/// browsers reread everything, since changes in between went unheard.
async fn relay(server: SharedConfig, changes: &broadcast::Sender<Change>) {
    use futures_util::StreamExt;
    let mut heard = false;
    let mut failures = 0;
    loop {
        if let Ok(response) = crate::shared::events(&server).await {
            failures = 0;
            if heard {
                let _ = changes.send(everything());
            }
            heard = true;
            // A failed body, an over-long line or a cut-off last line ends
            // this connection; the loop reopens it.
            let mut lines =
                std::pin::pin!(mash_model::lines::lines(response.bytes_stream(), MAX_LINE));
            while let Some(Ok(line)) = lines.next().await {
                if let Some(change) = server_change(&line) {
                    let _ = changes.send(change);
                }
            }
        }
        failures += 1;
        tokio::time::sleep(retry_delay(failures)).await;
    }
}

/// One line of the server's stream as a change to pass on, when it is one.
fn server_change(line: &[u8]) -> Option<Change> {
    let data = std::str::from_utf8(line).ok()?.strip_prefix("data:")?;
    let change: NodeChange = serde_json::from_str(data.trim()).ok()?;
    let all = change.all || change.chats.len() > MAX_CHATS;
    Some(Change {
        node: Some(change.node),
        revision: change.revision,
        chats: if all { Vec::new() } else { change.chats },
        all,
        records: change.records,
    })
}

/// The next event for one stream, or none when the stream should end.
async fn next(
    receiver: &mut broadcast::Receiver<Change>,
    closed: &mut watch::Receiver<bool>,
) -> Option<Change> {
    let mut behind = false;
    loop {
        tokio::select! {
            _ = closed.wait_for(|closed| *closed) => return None,
            change = receiver.recv() => match change {
                Ok(change) if behind => {
                    return Some(Change { node: None, chats: Vec::new(), all: true, ..change });
                }
                Ok(change) => return Some(change),
                Err(RecvError::Lagged(_)) => behind = true,
                Err(RecvError::Closed) => return None,
            },
        }
    }
}

pub(super) fn routes(router: aide::axum::ApiRouter<Arc<Dash>>) -> aide::axum::ApiRouter<Arc<Dash>> {
    router.api_route(
        "/api/events",
        aide::axum::routing::get_with(
            events,
            super::contract::reads::<Change>(
                "/api/events",
                "A text/event-stream of `change` events, each naming the chats that changed.",
            ),
        ),
    )
}

/// A stream of `change` events, with comment lines in between so that proxies
/// keep an idle connection open.
async fn events(State(state): State<Arc<Dash>>) -> Response {
    let live = &state.live;
    let Ok(permit) = live.streams.clone().try_acquire_owned() else {
        return (
            StatusCode::SERVICE_UNAVAILABLE,
            [(header::RETRY_AFTER, "30")],
            axum::Json(AppError::configuration(
                "too many dashboard tabs are listening for updates; close one",
            )),
        )
            .into_response();
    };
    let stream = futures_util::stream::unfold(
        (live.subscribe(), live.closed.subscribe(), permit),
        |(mut receiver, mut closed, permit)| async move {
            let change = next(&mut receiver, &mut closed).await?;
            let event = Event::default().event("change").json_data(&change).ok()?;
            Some((
                Ok::<_, std::convert::Infallible>(event),
                (receiver, closed, permit),
            ))
        },
    );
    Sse::new(stream)
        .keep_alive(KeepAlive::new().interval(live.pace.heartbeat))
        .into_response()
}

#[cfg(test)]
mod tests;
