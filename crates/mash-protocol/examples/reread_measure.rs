//! How long reading history again takes after an interpretation change, and
//! how soon the most recently changed chats are current (Beads mash-0dft).
//! Runs the client's whole index pass over copies of agent histories against
//! an in-process service that applies every upload at once, so it measures
//! the client's reading and queueing, not the history database. Prints
//! counts and times only.
//!
//! `reread_measure QUEUE CLAUDE_ROOT CODEX_ROOT index|all|claude PARALLEL`
//!
//! `index` runs a first pass that fills the queue's checkpoints. `all` and
//! `claude` then mark every checkpoint, or only Claude Code's, as read under
//! an earlier version, remove the parse caches a new build would not trust,
//! and time the pass that reads those sources again. Set
//! `MASH_TEST_API_TOKEN` to any value. The service listens on port 38711.
use axum::{Router, routing::post};
use mash_ingest::ingestion::{Command, Outcome, Receipt, Upload};
use mash_model::{AppError, provider::Provider};
use mash_protocol::delivery::scan;
use mash_search::config::SharedConfig;
use std::sync::{Arc, Mutex};
use std::time::Instant;

/// The newest re-read chats whose time to be current is reported.
const RECENT: usize = 50;

#[derive(Default)]
struct Log {
    /// Each attempt's source modification time, until it commits.
    attempts: std::collections::HashMap<String, i64>,
    /// Each committed source: its modification time and when it committed.
    commits: Vec<(i64, std::time::Duration)>,
    bytes: u64,
}

#[tokio::main]
async fn main() {
    if let Err(error) = run().await {
        eprintln!("measurement failed: {:?}", error.error);
        std::process::exit(1);
    }
}

async fn run() -> Result<(), AppError> {
    let arguments: Vec<String> = std::env::args().collect();
    let [_, queue, claude, codex, mode, parallel] = arguments.as_slice() else {
        return Err(AppError::usage(
            "reread_measure QUEUE CLAUDE_ROOT CODEX_ROOT index|all|claude PARALLEL",
        ));
    };
    let parallel: usize = parallel
        .parse()
        .map_err(|_| AppError::usage("PARALLEL is a number"))?;
    let queue = std::path::Path::new(queue);
    match mode.as_str() {
        "index" => {}
        "all" => outdate(queue, None)?,
        "claude" => outdate(queue, Some(Provider::ClaudeCode))?,
        _ => return Err(AppError::usage("mode is index, all or claude")),
    }
    let started = Instant::now();
    let log = Arc::new(Mutex::new(Log::default()));
    let config = service(log.clone(), started).await;
    let options = mash_ingest::IndexOptions {
        providers: [
            (Provider::ClaudeCode, vec![claude.into()]),
            (Provider::Codex, vec![codex.into()]),
        ]
        .into_iter()
        .collect(),
        roots_are_authoritative: true,
        since_days: None,
        reach: mash_ingest::discovery::Reach::Everything,
    };
    let policy = scan::Policy {
        attachments: mash_model::attachments::Configuration::default(),
        redaction: mash_model::redaction::Policy::ON,
        reread: false,
        parallel_reads: parallel,
    };
    let summary = scan::run(&config, queue, options, policy, scan::Packages::default()).await?;
    let elapsed = started.elapsed();
    let log = log.lock().map_err(|_| AppError::internal("log poisoned"))?;
    let mut commits = log.commits.clone();
    commits.sort_by_key(|(modified, _)| std::cmp::Reverse(*modified));
    let recent = commits
        .iter()
        .take(RECENT)
        .map(|(_, at)| *at)
        .max()
        .unwrap_or_default();
    println!(
        "mode={mode} parallel={parallel} scanned={} uploaded={} unchanged={} commits={} uploaded_mib={} seconds={:.1} newest_{RECENT}_current_seconds={:.1}",
        summary.scanned_sources,
        summary.uploaded_sources,
        summary.unchanged_sources,
        commits.len(),
        log.bytes / (1024 * 1024),
        elapsed.as_secs_f64(),
        recent.as_secs_f64(),
    );
    Ok(())
}

/// Mark checkpoints and delta bases as read under an earlier version, as an
/// upgrade that changes one agent's reading (or all) finds them, and drop
/// the parse caches, which a new build does not trust.
fn outdate(queue: &std::path::Path, provider: Option<Provider>) -> Result<(), AppError> {
    let connection =
        rusqlite::Connection::open(queue.join("queue.sqlite3")).map_err(AppError::database)?;
    let pattern = provider.map_or_else(|| "%".to_owned(), |provider| format!("{provider}:%"));
    // Checkpoints and delta bases alike carry the reading's version.
    for (table, column) in [("checkpoints", "stamp"), ("bases", "base")] {
        connection
            .execute(
                &format!(
                    "UPDATE {table} SET {column} = json_set({column}, '$.interpretation_version',
                         json_extract({column}, '$.interpretation_version') - 1)
                     WHERE source LIKE ?1"
                ),
                [&pattern],
            )
            .map_err(AppError::database)?;
    }
    for entry in std::fs::read_dir(queue).map_err(AppError::io)? {
        let path = entry.map_err(AppError::io)?.path();
        let name = path
            .file_name()
            .map(|name| name.to_string_lossy().into_owned());
        if name.is_some_and(|name| name.starts_with("parse") || name.starts_with("prepared")) {
            std::fs::remove_file(&path).map_err(AppError::io)?;
        }
    }
    Ok(())
}

/// A service that applies every upload and logs when each source commits.
async fn service(log: Arc<Mutex<Log>>, started: Instant) -> SharedConfig {
    use mash_model::service_protocol::{OLDEST_HEADER, PROTOCOL, PROTOCOL_HEADER, VERSION_HEADER};
    let app = Router::new().route(
        "/v1/ingestion",
        post(move |body: axum::body::Bytes| {
            let log = log.clone();
            async move {
                let upload: Upload = serde_json::from_slice(&body).unwrap();
                upload.validate().unwrap();
                let mut log = log.lock().unwrap();
                log.bytes += body.len() as u64;
                match &upload.command {
                    Command::BeginSource {
                        attempt: id, stamp, ..
                    } => {
                        log.attempts.insert(id.clone(), stamp.modified_ns);
                    }
                    Command::CommitSource { attempt: id, .. } => {
                        if let Some(modified) = log.attempts.remove(id) {
                            log.commits.push((modified, started.elapsed()));
                        }
                    }
                    _ => {}
                }
                let mut response =
                    axum::response::IntoResponse::into_response(axum::Json(Receipt {
                        instance: upload.instance,
                        sequence: upload.sequence,
                        digest: upload.digest,
                        history_revision: upload.sequence,
                        outcome: Outcome::Applied,
                    }));
                let headers = response.headers_mut();
                headers.insert(PROTOCOL_HEADER, PROTOCOL.into());
                headers.insert(OLDEST_HEADER, (PROTOCOL - 1).into());
                headers.insert(VERSION_HEADER, "0.5.0".parse().unwrap());
                response
            }
        }),
    );
    // One address for every run: the queue belongs to the address it was
    // filled for.
    let listener = tokio::net::TcpListener::bind("127.0.0.1:38711")
        .await
        .unwrap();
    let address = listener.local_addr().unwrap();
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    SharedConfig {
        group_id: "group".into(),
        node_id: "machine".into(),
        api_url: format!("http://{address}"),
        token_env: "MASH_TEST_API_TOKEN".into(),
        publication_redaction: mash_model::redaction::Policy::ON,
    }
}
