//! What one pass uploads for a long native session that grew by a few
//! records, sent whole and as a delta (GitHub #351). Reads a Claude Code or
//! Codex JSONL file without changing it: a private copy without its last
//! records stands for the previous read, then the copy is completed. Prints
//! counts and sizes only; no history leaves memory.
//!
//! `delta_measure claude|codex PATH RECORDS_TO_DROP`
use mash_model::AppError;
use mash_silver::ingestion::{Command, Outcome, Receipt, Stamp};
use mash_sync::delivery::{Queue, capture};
use std::io::{BufRead, Write};

fn main() {
    if let Err(error) = run() {
        eprintln!("measurement failed: {:?}", error.error.kind);
        std::process::exit(1);
    }
}

fn parse(provider: &str, path: &std::path::Path) -> Result<mash_silver::Chat, AppError> {
    let parsed = if provider == "codex" {
        mash_silver::parsers::parse_codex(path)?
    } else {
        mash_silver::parsers::parse_claude(path)?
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
    chat: mash_silver::Chat,
    attempt: &str,
    whole: bool,
) -> Result<(usize, usize, usize, Option<u64>), AppError> {
    let source = mash_silver::ingestion::Source::from_native(chat.provider, &chat.source);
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
            interpretation_version: mash_silver::certificate::INTERPRETATION_VERSION,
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
    let queue_directory = scratch.path().join("queue");
    let mut queue = Queue::open(&queue_directory, "measure")?;
    write(lines.len() - drop.min(lines.len()))?;
    let (previous, previous_messages, _, _) =
        send(&mut queue, parse(provider, &copy)?, "previous", true)?;
    write(lines.len())?;
    let started = std::time::Instant::now();
    let (delta, sent, lineage, base) = send(&mut queue, parse(provider, &copy)?, "delta", false)?;
    let delta_ms = started.elapsed().as_millis();
    let started = std::time::Instant::now();
    let (whole, messages, whole_lineage, _) =
        send(&mut queue, parse(provider, &copy)?, "whole", true)?;
    let whole_ms = started.elapsed().as_millis();
    println!(
        "{provider}: {} records, {messages} messages (previous read {previous_messages}, {:.1} MB). Whole: {:.1} MB uploaded ({:.1} MB lineage), read and queued in {whole_ms} ms. Delta: base {base:?}, {sent} messages, {:.3} MB uploaded ({:.3} MB lineage), read and queued in {delta_ms} ms.",
        lines.len(),
        megabytes(previous),
        megabytes(whole),
        megabytes(whole_lineage),
        megabytes(delta),
        megabytes(lineage),
    );
    Ok(())
}

#[expect(clippy::cast_precision_loss, reason = "megabytes, for reading")]
fn megabytes(bytes: usize) -> f64 {
    bytes as f64 / 1e6
}
