//! The usage log at the service's door: each history read the service
//! answers (search, view, a page of a chat, a chat list, a memory list,
//! lookup or recall) is recorded once, by its route, as one event of
//! `mash_history::history::usage`.
//!
//! Who asked comes from the credential (the machine) and from optional
//! headers (`mash_model::caller`); a client that sends none is recorded
//! without them. Recording never slows or fails a read: events go through a
//! bounded channel to one writer task, and a full channel drops the event.
//! A second task deletes events past the configured retention every hour.
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use axum::Json;
use axum::extract::{Extension, FromRequestParts, State};
use axum::http::request::Parts;
use mash_history::history::usage::{Event, Operation, Outcome, Reference};
use mash_model::{caller, redaction};
use mash_protocol::shared::server::configuration::Usage;

use super::{ApiError, App, Identity};

pub(crate) mod client;

/// Events waiting for the writer; more are dropped.
const QUEUE: usize = 1024;
/// The most events written in one transaction.
const BATCH: usize = 64;
/// The most events one retention statement deletes.
const PRUNE_BATCH: i64 = 5000;
/// How often retention runs, and how long after the server starts.
const PRUNE_EVERY: Duration = Duration::from_hours(1);
const PRUNE_FIRST: Duration = Duration::from_mins(1);

/// Where answered reads are sent to be recorded.
#[derive(Clone, Default)]
pub(crate) struct Recorder {
    sender: Option<tokio::sync::mpsc::Sender<Event>>,
    dropped: Arc<AtomicU64>,
    retention_ms: i64,
}

impl Recorder {
    /// Start the writer, unless `settings` turn recording off, and the
    /// retention task, which runs either way so old events still go.
    pub(crate) fn start(
        history: mash_history::history::HistoryStore,
        settings: Usage,
        deployment: crate::deployment::Gate,
    ) -> Self {
        let pruning = history.clone();
        let pruning_gate = deployment.clone();
        tokio::spawn(async move {
            pruning_gate.wait().await;
            tokio::time::sleep(PRUNE_FIRST).await;
            loop {
                prune(&pruning, settings.retention_ms()).await;
                tokio::time::sleep(PRUNE_EVERY).await;
            }
        });
        if !settings.record {
            return Self::default();
        }
        let (sender, mut receiver) = tokio::sync::mpsc::channel(QUEUE);
        tokio::spawn(async move {
            deployment.wait().await;
            let mut events = Vec::with_capacity(BATCH);
            while receiver.recv_many(&mut events, BATCH).await > 0 {
                if let Err(error) = history.record_usage(&events).await {
                    tracing::warn!(message = %error.error.message, events = events.len(), "could not record usage events");
                }
                events.clear();
            }
        });
        Self {
            sender: Some(sender),
            dropped: Arc::default(),
            retention_ms: settings.retention_ms(),
        }
    }

    /// Say on a record's read counts whether this service keeps the log
    /// they are counted from, so no reads is told apart from no log.
    pub(crate) fn mark(&self, record: &mut crate::records::Record) {
        if let Some(reads) = &mut record.reads {
            reads.recording = Some(self.sender.is_some());
        }
    }

    fn submit(&self, event: Event) {
        let Some(sender) = &self.sender else {
            return;
        };
        if sender.try_send(event).is_err() {
            let dropped = self.dropped.fetch_add(1, Ordering::Relaxed) + 1;
            tracing::debug!(dropped, "usage log queue is full; dropped an event");
        }
    }
}

/// Delete everything older than the retention, a bounded batch at a time.
async fn prune(history: &mash_history::history::HistoryStore, retention_ms: i64) {
    let cutoff = now_ms().saturating_sub(retention_ms);
    loop {
        match history.prune_usage(cutoff, PRUNE_BATCH).await {
            Ok(deleted) if deleted >= PRUNE_BATCH.unsigned_abs() => {}
            Ok(_) => break,
            Err(error) => {
                tracing::warn!(message = %error.error.message, "could not prune the usage log");
                break;
            }
        }
    }
}

fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |since| {
            i64::try_from(since.as_millis()).unwrap_or(i64::MAX)
        })
}

/// A read as it arrived: who asked, as the request said, and when.
#[derive(Clone)]
pub(crate) struct Asking {
    said: caller::Caller,
    mash_version: Option<String>,
    at_ms: i64,
    started: Instant,
}

impl<S: Send + Sync> FromRequestParts<S> for Asking {
    type Rejection = std::convert::Infallible;

    fn from_request_parts(
        parts: &mut Parts,
        _: &S,
    ) -> impl Future<Output = Result<Self, Self::Rejection>> + Send {
        let headers = &parts.headers;
        std::future::ready(Ok(Self {
            said: caller::Caller::from_headers(|name| {
                headers.get(name).map(axum::http::HeaderValue::as_bytes)
            }),
            mash_version: parts
                .extensions
                .get::<super::window::Client>()
                .and_then(|client| client.version.clone()),
            at_ms: now_ms(),
            started: Instant::now(),
        }))
    }
}

impl aide::OperationInput for Asking {}

/// What a read asked for. `query` is its words; `parameters` the rest of the
/// request, without text or vectors; `named` the chats or memories the
/// request itself named.
pub(crate) struct Read {
    pub operation: Operation,
    pub query: Option<String>,
    pub parameters: serde_json::Value,
    pub named: Vec<Reference>,
}

impl Read {
    pub(crate) fn new(operation: Operation) -> Self {
        Self {
            operation,
            query: None,
            parameters: serde_json::Value::Object(serde_json::Map::new()),
            named: Vec::new(),
        }
    }

    /// `request` without the fields in `text`, whose words become the query.
    pub(crate) fn of(
        operation: Operation,
        request: &impl serde::Serialize,
        text: &[&str],
        dropped: &[&str],
    ) -> Self {
        let mut read = Self::new(operation);
        let Ok(serde_json::Value::Object(mut fields)) = serde_json::to_value(request) else {
            return read;
        };
        let words: Vec<String> = text
            .iter()
            .filter_map(|name| fields.remove(*name))
            .filter_map(|value| value.as_str().map(str::to_owned))
            .filter(|value| !value.trim().is_empty())
            .collect();
        read.query = (!words.is_empty()).then(|| words.join(" "));
        for name in dropped {
            fields.remove(*name);
        }
        fields.retain(|_, value| !value.is_null());
        read.parameters = serde_json::Value::Object(fields);
        read
    }
}

impl Asking {
    /// Whether one of Mash's plugin hooks made the read for an agent, as the
    /// read signal tells it (`memory_reads`): the caller's kind, or a client
    /// named like a hook.
    pub(crate) fn injected(&self) -> bool {
        self.said.kind == Some(caller::Kind::Hook)
            || self
                .said
                .client
                .as_deref()
                .is_some_and(caller::Kind::hook_name)
    }

    /// Record `read` with how `answer` went; `returned` names what a
    /// successful answer held: its item count and references to them.
    pub(crate) fn answered<T>(
        self,
        app: &App,
        identity: &Identity,
        mut read: Read,
        answer: &Result<T, ApiError>,
        returned: impl FnOnce(&T) -> (Option<u64>, Vec<Reference>),
    ) {
        let (outcome, error_kind, result_count, mut results) = match answer {
            Ok(answer) => {
                let (count, results) = returned(answer);
                (Outcome::Ok, None, count, results)
            }
            Err(ApiError(_, error)) => (
                Outcome::Error,
                serde_json::to_value(error.error.kind)
                    .ok()
                    .and_then(|kind| kind.as_str().map(str::to_owned)),
                None,
                Vec::new(),
            ),
        };
        results.truncate(mash_history::history::usage::MAX_REFERENCES);
        read.named.append(&mut results);
        masked(&mut read.parameters);
        app.usage.submit(Event {
            group_id: identity.group_id.clone(),
            node_id: identity.node_id.clone(),
            at_ms: self.at_ms,
            operation: read.operation,
            caller: self.said.kind,
            client: self.said.client,
            client_version: self.said.client_version,
            mash_version: self.mash_version,
            caller_session: self.said.session,
            call_id: self.said.call_id,
            query: read.query.map(|query| redaction::Policy::ON.text(&query)),
            parameters: read.parameters,
            outcome,
            error_kind,
            result_count,
            results: read.named,
            latency_ms: u64::try_from(self.started.elapsed().as_millis()).unwrap_or(u64::MAX),
        });
    }
}

impl Asking {
    /// Record work the asking machine did and timed itself, such as a
    /// question answered in steps: its own elapsed time stands for latency.
    pub(crate) fn reported(
        self,
        app: &App,
        identity: &Identity,
        mut read: Read,
        latency_ms: u64,
        outcome: Outcome,
        result_count: Option<u64>,
    ) {
        read.named
            .truncate(mash_history::history::usage::MAX_REFERENCES);
        masked(&mut read.parameters);
        app.usage.submit(Event {
            group_id: identity.group_id.clone(),
            node_id: identity.node_id.clone(),
            at_ms: self
                .at_ms
                .saturating_sub(i64::try_from(latency_ms).unwrap_or(0)),
            operation: read.operation,
            caller: self.said.kind,
            client: self.said.client,
            client_version: self.said.client_version,
            mash_version: self.mash_version,
            caller_session: self.said.session,
            call_id: self.said.call_id,
            query: read.query.map(|query| redaction::Policy::ON.text(&query)),
            parameters: read.parameters,
            outcome,
            error_kind: None,
            result_count,
            results: read.named,
            latency_ms,
        });
    }
}

/// Mask every string in `value`, as displayed history is masked.
fn masked(value: &mut serde_json::Value) {
    match value {
        serde_json::Value::String(text) => *text = redaction::Policy::ON.text(text),
        serde_json::Value::Array(items) => items.iter_mut().for_each(masked),
        serde_json::Value::Object(fields) => fields.values_mut().for_each(masked),
        _ => {}
    }
}

/// How many events a clear deleted.
#[derive(serde::Serialize, serde::Deserialize, schemars::JsonSchema)]
pub(crate) struct Cleared {
    pub deleted: u64,
}

/// Delete the usage log of the caller's group, from every machine in it.
pub(crate) async fn clear(
    State(app): State<App>,
    Extension(identity): Extension<Identity>,
) -> Result<Json<Cleared>, ApiError> {
    let deleted = app.store.history().clear_usage(&identity.group_id).await?;
    Ok(Json(Cleared { deleted }))
}
