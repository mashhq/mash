//! What the upload queue writes per acknowledged upload. Runs one workload
//! against a queue directory, which may be a private copy of a real one,
//! acknowledging every command as applied without a service. Run it under
//! `strace -c` to count syncs; it prints the bytes this process wrote.
//!
//! `queue_measure DIR TARGET idle COUNT`: COUNT watcher passes that find
//! nothing new (three providers, each `StartScan`, `ObserveSources` of 512
//! and `FinishScan`).
//! `queue_measure DIR TARGET source COUNT FILE`: COUNT whole uploads of the
//! Claude Code session in FILE, each leaving a checkpoint and a base.
use mash_ingest::ingestion::{Command, Observation, Outcome, Receipt, Source, Stamp};
use mash_model::{AppError, provider::Provider};
use mash_protocol::delivery::{Queue, capture};

fn main() {
    if let Err(error) = run() {
        eprintln!("measurement failed: {}", error.error.message);
        std::process::exit(1);
    }
}

fn stamp(provider: Provider, size: u64) -> Stamp {
    Stamp {
        size_bytes: size,
        modified_ns: 1,
        fingerprint: format!("measure:{size:064}"),
        interpretation_version: mash_ingest::certificate::interpretation_version(provider),
    }
}

/// Acknowledge everything queued as applied; returns how many.
fn deliver(queue: &mut Queue) -> Result<u64, AppError> {
    let mut acknowledged = 0;
    while let Some(upload) = queue.front()? {
        queue.acknowledge(&Receipt {
            instance: upload.instance,
            sequence: upload.sequence,
            digest: upload.digest,
            history_revision: upload.sequence,
            outcome: Outcome::Applied,
        })?;
        acknowledged += 1;
    }
    Ok(acknowledged)
}

fn idle(queue: &mut Queue, pass: u64) -> Result<u64, AppError> {
    let mut acknowledged = 0;
    for provider in [Provider::ClaudeCode, Provider::Codex, Provider::Copilot] {
        let scan = format!("scan-{pass}-{}", provider.as_str());
        let sources = (0..512u64)
            .map(|key| Observation {
                source: Source {
                    provider,
                    key: format!("{key:064x}"),
                },
                stamp: stamp(provider, key),
            })
            .collect();
        for command in [
            Command::StartScan {
                scan: scan.clone(),
                provider,
                authoritative: true,
                cutoff_modified_ns: None,
                selection: mash_ingest::ingestion::Selection::Everything,
                interpretation_version: mash_ingest::certificate::interpretation_version(provider),
            },
            Command::ObserveSources {
                scan: scan.clone(),
                sources,
            },
            Command::FinishScan {
                scan,
                complete: true,
            },
        ] {
            queue.enqueue([Ok(command)], None)?;
            acknowledged += deliver(queue)?;
        }
    }
    Ok(acknowledged)
}

fn source(queue: &mut Queue, upload: u64, file: &std::path::Path) -> Result<u64, AppError> {
    let chat = mash_ingest::Parser::Custom(|source| {
        mash_ingest::parsers::parse_claude(&source.identity.path)
    })
    .parse(&mash_ingest::HistorySource::file(file))?
    .chat
    .ok_or_else(|| AppError::usage("the file holds no chat"))?;
    capture::enqueue(
        queue,
        format!("scan-{upload}"),
        format!("attempt-{upload}"),
        chat,
        stamp(Provider::ClaudeCode, upload),
        capture::Reading {
            attachments: mash_model::attachments::Configuration::default(),
            policy: mash_model::redaction::Policy::ON,
            recipe: String::new(),
            base: None,
        },
    )?;
    deliver(queue)
}

fn written() -> u64 {
    std::fs::read_to_string("/proc/self/io")
        .ok()
        .and_then(|io| {
            io.lines()
                .find_map(|line| line.strip_prefix("wchar: ")?.parse().ok())
        })
        .unwrap_or(0)
}

fn run() -> Result<(), AppError> {
    let arguments: Vec<String> = std::env::args().collect();
    let usage = || AppError::usage("queue_measure DIR TARGET idle|source COUNT [FILE]");
    let [_, directory, target, scenario, count, ..] = arguments.as_slice() else {
        return Err(usage());
    };
    let count: u64 = count.parse().map_err(|_| usage())?;
    let mut queue = Queue::open(std::path::Path::new(directory), target)?;
    let (before, started) = (written(), std::time::Instant::now());
    let mut acknowledged = 0;
    for unit in 0..count {
        acknowledged += match (scenario.as_str(), arguments.get(5)) {
            ("idle", _) => idle(&mut queue, unit)?,
            ("source", Some(file)) => source(&mut queue, unit, std::path::Path::new(file))?,
            _ => return Err(usage()),
        };
    }
    let (bytes, elapsed) = (written() - before, started.elapsed());
    println!(
        "{scenario}: {count} units, {acknowledged} acknowledgements, {} bytes written per acknowledgement (enqueue included), {:.2} ms per acknowledgement",
        bytes / acknowledged.max(1),
        elapsed.as_secs_f64() * 1000.0 / count_f64(acknowledged.max(1))
    );
    Ok(())
}

#[expect(clippy::cast_precision_loss, reason = "a rate, for reading")]
fn count_f64(count: u64) -> f64 {
    count as f64
}
