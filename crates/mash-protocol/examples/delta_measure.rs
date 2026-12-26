//! What one pass uploads for a long native session that grew by a few
//! records, sent whole and as a delta (GitHub #351). Reads a Claude Code or
//! Codex JSONL file without changing it: a private copy without its last
//! records stands for the previous read, then the copy is completed. Prints
//! counts and sizes only; caches stay in the private copy.
//!
//! `delta_measure claude|codex PATH RECORDS_TO_DROP`
use mash_ingest::ingestion::{Command, Outcome, Receipt, Stamp};
use mash_model::AppError;
use mash_protocol::delivery::{Queue, capture};
use std::io::{BufRead, Write};

fn main() {
    if let Err(error) = run() {
        eprintln!("measurement failed: {:?}", error.error.kind);
        std::process::exit(1);
    }
}

/// Read the file as the client does, resuming `kept` when it holds.
fn read(
    path: &std::path::Path,
    provider: &str,
    kept: Option<&mash_ingest::resume::Kept>,
) -> Result<mash_ingest::Chat, AppError> {
    let provider = if provider == "codex" {
        mash_model::provider::Provider::Codex
    } else {
        mash_model::provider::Provider::ClaudeCode
    };
    let parsed = if let Some(kept) = kept {
        let mut stamp = mash_ingest::source_stamp_for(&mash_ingest::SourceIdentity::file(path))?;
        mash_ingest::resume::parse(path, provider, &mut stamp, kept)?.0
    } else {
        match provider {
            mash_model::provider::Provider::ClaudeCode => {
                mash_ingest::parsers::parse_claude(path)?
            }
            _ => mash_ingest::parsers::parse_codex(path)?,
        }
    };
    parsed
        .chat
        .ok_or_else(|| AppError::usage("the file holds no chat"))
}

/// Send what is queued, applied, and count it: bytes, messages and lineage.
fn deliver(queue: &mut Queue) -> Result<(usize, usize, usize, Option<u64>), AppError> {
    let (mut bytes, mut messages, mut lineage, mut base) = (0, 0, 0, None);
    while let Some(upload) = queue.front()? {
        let size = serde_json::to_vec(&upload).map_or(0, |encoded| encoded.len());
        bytes += size;
        match &upload.command {
            Command::AppendMessages { messages: sent, .. } => messages += sent.len(),
            Command::AppendLineage { .. } => lineage += size,
            Command::BeginSource { base: sent, .. } => {
                base = sent.as_ref().map(|base| base.messages);
            }
            _ => {}
        }
        queue.acknowledge(&Receipt {
            instance: upload.instance,
            sequence: upload.sequence,
            digest: upload.digest,
            history_revision: 1,
            outcome: Outcome::Applied,
        })?;
    }
    Ok((bytes, messages, lineage, base))
}

fn send(
    queue: &mut Queue,
    chat: mash_ingest::Chat,
    attempt: &str,
    whole: bool,
) -> Result<(usize, usize, usize, Option<u64>), AppError> {
    let source = mash_ingest::ingestion::Source::from_native(chat.provider, &chat.source);
    let base = if whole { None } else { queue.base(&source) };
    capture::enqueue(
        queue,
        "scan".into(),
        attempt.into(),
        chat,
        Stamp {
            size_bytes: 1,
            modified_ns: 1,
            fingerprint: String::new(),
            interpretation_version: mash_ingest::certificate::interpretation_version(
                source.provider,
            ),
        },
        capture::Reading {
            attachments: mash_model::attachments::Configuration::default(),
            policy: mash_model::redaction::Policy::ON,
            recipe: String::new(),
            base,
        },
    )?;
    deliver(queue)
}

fn run() -> Result<(), AppError> {
    let arguments: Vec<String> = std::env::args().collect();
    let [_, provider, path, drop] = arguments.as_slice() else {
        return Err(AppError::usage(
            "delta_measure claude|codex PATH RECORDS_TO_DROP",
        ));
    };
    let drop: usize = drop
        .parse()
        .map_err(|_| AppError::usage("records to drop"))?;
    let lines: Vec<String> =
        std::io::BufReader::new(std::fs::File::open(path).map_err(AppError::io)?)
            .lines()
            .collect::<Result<_, _>>()
            .map_err(AppError::io)?;
    let scratch = tempfile::tempdir().map_err(AppError::io)?;
    let copy = scratch.path().join("session.jsonl");
    let write = |count: usize| -> Result<(), AppError> {
        let mut file = std::fs::File::create(&copy).map_err(AppError::io)?;
        for line in &lines[..count] {
            writeln!(file, "{line}").map_err(AppError::io)?;
        }
        file.sync_all().map_err(AppError::io)
    };
    write(lines.len() - drop.min(lines.len()))?;
    // Two clients read the earlier file twice: once whole, once with its
    // base, which leaves each message's sent digest and the parse to resume.
    let mut clients = Vec::new();
    for name in ["before", "after"] {
        let mut queue = Queue::open(&scratch.path().join(name), "measure")?;
        let kept = mash_ingest::resume::Kept {
            manifest: scratch.path().join(format!("{name}-manifest.json")),
            log: scratch.path().join(format!("{name}-log.jsonl")),
        };
        let parsed = read(&copy, provider, Some(&kept))?;
        send(&mut queue, parsed, "first", true)?;
        let parsed = read(&copy, provider, Some(&kept))?;
        send(&mut queue, parsed, "again", false)?;
        clients.push((queue, kept));
    }
    write(lines.len())?;
    let mut report = Vec::new();
    for (name, (mut queue, kept)) in ["before", "after"].into_iter().zip(clients) {
        // The client before this change kept neither.
        let kept = if name == "before" {
            for entry in std::fs::read_dir(scratch.path().join(name)).map_err(AppError::io)? {
                let path = entry.map_err(AppError::io)?.path();
                if path
                    .file_name()
                    .and_then(|name| name.to_str())
                    .is_some_and(|name| name.starts_with("prepared-"))
                {
                    std::fs::remove_file(path).map_err(AppError::io)?;
                }
            }
            None
        } else {
            Some(&kept)
        };
        let started = std::time::Instant::now();
        let parsed = read(&copy, provider, kept)?;
        let (bytes, sent, lineage, base) = send(&mut queue, parsed, name, false)?;
        report.push(format!(
            "{name}: base {base:?}, {sent} messages, {:.3} MB uploaded ({:.3} MB lineage), read and queued in {} ms",
            megabytes(bytes),
            megabytes(lineage),
            started.elapsed().as_millis()
        ));
    }
    println!("{provider}: {} records. {}", lines.len(), report.join(". "));
    Ok(())
}

#[expect(clippy::cast_precision_loss, reason = "megabytes, for reading")]
fn megabytes(bytes: usize) -> f64 {
    bytes as f64 / 1e6
}
