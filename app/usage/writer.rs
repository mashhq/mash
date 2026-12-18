//! The one thread that writes the usage log.
//!
//! Callers hand rows to a bounded channel with `try_send`, so recording costs
//! a queue push and never waits on SQLite or on another process holding the
//! log. A full channel means the writer has fallen behind: the row is dropped
//! and counted, and the count is stored with the next batch the writer
//! commits. The writer is a dedicated thread rather than a runtime task
//! because SQLite blocks; it batches what has queued up into one transaction
//! per log. After writing, it deletes calls older than the configuration's
//! retention, a bounded batch at a time and once an hour when caught up.
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{self, Receiver, SyncSender, TrySendError};
use std::time::{Duration, Instant};

use super::Call;

/// Rows that may wait for the writer. A burst larger than this means the
/// writer is stuck (a disk problem, a lock held for long), not merely busy.
const CAPACITY: usize = 1024;
/// The most rows one transaction commits.
const BATCH: usize = 256;

pub(super) enum Message {
    /// A call for the log beside the configuration at this path.
    Call(PathBuf, Box<Call>),
    Flush(mpsc::Sender<()>),
}

/// The sending side of the writer's channel, and the count of rows it dropped.
pub(super) struct Queue {
    sender: SyncSender<Message>,
    dropped: AtomicU64,
}

impl Queue {
    /// A queue whose rows are written by a new writer thread, or `None` when
    /// the thread cannot be started (the rows are then dropped and counted).
    fn start(capacity: usize) -> Option<Self> {
        let (sender, receiver) = mpsc::sync_channel(capacity);
        std::thread::Builder::new()
            .name("mash-usage".to_owned())
            .spawn(move || run(&receiver))
            .ok()?;
        Some(Self {
            sender,
            dropped: AtomicU64::new(0),
        })
    }

    /// Queue `call` without waiting; a full or closed channel drops it and
    /// returns `false`.
    pub(super) fn offer(&self, configuration: PathBuf, call: Call) -> bool {
        match self
            .sender
            .try_send(Message::Call(configuration, Box::new(call)))
        {
            Ok(()) => true,
            Err(TrySendError::Full(_) | TrySendError::Disconnected(_)) => {
                self.dropped.fetch_add(1, Ordering::Relaxed);
                false
            }
        }
    }

    /// Wait until everything queued before this call has been written.
    pub(super) fn flush(&self, timeout: Duration) -> bool {
        let deadline = Instant::now() + timeout;
        let (done, written) = mpsc::channel();
        let mut message = Message::Flush(done);
        loop {
            match self.sender.try_send(message) {
                Ok(()) => break,
                Err(TrySendError::Full(returned)) if Instant::now() < deadline => {
                    message = returned;
                    std::thread::sleep(Duration::from_millis(5));
                }
                Err(_) => return false,
            }
        }
        written
            .recv_timeout(deadline.saturating_duration_since(Instant::now()))
            .is_ok()
    }

    #[cfg(test)]
    pub(super) fn dropped(&self) -> u64 {
        self.dropped.load(Ordering::Relaxed)
    }

    /// A queue nothing reads, for proving that a stalled writer drops rows
    /// instead of blocking the caller. The receiver is returned so the
    /// channel stays open.
    #[cfg(test)]
    pub(super) fn stalled(capacity: usize) -> (Self, Receiver<Message>) {
        let (sender, receiver) = mpsc::sync_channel(capacity);
        (
            Self {
                sender,
                dropped: AtomicU64::new(0),
            },
            receiver,
        )
    }
}

fn queue() -> Option<&'static Queue> {
    static QUEUE: OnceLock<Option<Queue>> = OnceLock::new();
    QUEUE.get_or_init(|| Queue::start(CAPACITY)).as_ref()
}

/// Rows dropped since this process started, not yet stored in a log.
static UNREPORTED: AtomicU64 = AtomicU64::new(0);

pub(super) fn submit(configuration: PathBuf, call: Call) {
    let queued = queue().is_some_and(|queue| queue.offer(configuration, call));
    if !queued {
        UNREPORTED.fetch_add(1, Ordering::Relaxed);
    }
}

pub(super) fn flush(timeout: Duration) -> bool {
    queue().is_some_and(|queue| queue.flush(timeout))
}

/// An open log and when it is next pruned.
struct Log {
    connection: rusqlite::Connection,
    retention_ms: i64,
    prune_at: Instant,
}

fn run(receiver: &Receiver<Message>) {
    let mut logs: HashMap<PathBuf, Log> = HashMap::new();
    while let Ok(first) = receiver.recv() {
        let mut pending = vec![first];
        while pending.len() < BATCH {
            match receiver.try_recv() {
                Ok(message) => pending.push(message),
                Err(_) => break,
            }
        }
        let mut calls: HashMap<PathBuf, Vec<Call>> = HashMap::new();
        let mut flushes = Vec::new();
        for message in pending {
            match message {
                Message::Call(path, call) => calls.entry(path).or_default().push(*call),
                Message::Flush(done) => flushes.push(done),
            }
        }
        for (configuration, rows) in calls {
            let dropped = UNREPORTED.swap(0, Ordering::Relaxed);
            if let Err(error) = write(&mut logs, &configuration, &rows, dropped) {
                // A log that cannot be written keeps the drop count for the
                // next one and is opened afresh next time.
                UNREPORTED.fetch_add(dropped, Ordering::Relaxed);
                logs.remove(&configuration);
                tracing::debug!(target: "mash::usage", error = %error.error.message, "usage log write failed");
            }
        }
        for done in flushes {
            let _ = done.send(());
        }
    }
}

fn write(
    logs: &mut HashMap<PathBuf, Log>,
    configuration: &PathBuf,
    rows: &[Call],
    dropped: u64,
) -> Result<(), crate::AppError> {
    if !logs.contains_key(configuration) {
        let path = super::path_for(configuration);
        // The log lives beside an index, so it is written only once Mash's
        // data directory exists. A command that failed before Mash created
        // it, or `mash uninstall` after removing it, must not bring the
        // directory back just to log the call.
        if !path.parent().is_some_and(Path::is_dir) {
            return Ok(());
        }
        let log = Log {
            connection: super::store::open(&path)?,
            retention_ms: retention_ms(configuration),
            prune_at: Instant::now(),
        };
        logs.insert(configuration.clone(), log);
    }
    let Some(log) = logs.get_mut(configuration) else {
        return Ok(());
    };
    let target = crate::config::load(Some(configuration))
        .ok()
        .as_ref()
        .and_then(super::outbox::target);
    let written =
        super::store::insert_with_outbox(&mut log.connection, rows, dropped, target.as_deref());
    let pending: bool = log
        .connection
        .query_row("SELECT EXISTS(SELECT 1 FROM usage_outbox)", [], |row| {
            row.get(0)
        })
        .unwrap_or(false);
    if target.is_some() || pending {
        super::outbox::schedule(configuration);
    }
    if Instant::now() >= log.prune_at {
        let cutoff = now_ms().saturating_sub(log.retention_ms);
        // The calls are written either way; a failed pass is tried again
        // in an hour, and a full batch means more are due with the next write.
        match super::retention::prune(&mut log.connection, cutoff) {
            Ok(deleted)
                if i64::try_from(deleted).unwrap_or(i64::MAX) >= super::retention::PRUNE_BATCH => {}
            Ok(_) => log.prune_at = Instant::now() + super::retention::PRUNE_EVERY,
            Err(error) => {
                log.prune_at = Instant::now() + super::retention::PRUNE_EVERY;
                tracing::debug!(target: "mash::usage", error = %error.error.message, "usage log pruning failed");
            }
        }
    }
    written
}

/// The retention the configuration sets, read once per log by this thread;
/// a configuration that does not load keeps the default.
fn retention_ms(configuration: &Path) -> i64 {
    crate::config::load(Some(configuration))
        .map_or_default(|resolved| resolved.usage)
        .retention_ms()
}

pub(super) fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |since| {
            i64::try_from(since.as_millis()).unwrap_or(i64::MAX)
        })
}
