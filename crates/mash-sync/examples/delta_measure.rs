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

/// Read the file as the client does, resuming `kept` when it holds.
fn read(
    path: &std::path::Path,
    provider: &str,
    kept: Option<mash_silver::resume::Resume>,
) -> Result<(mash_silver::Chat, Option<mash_silver::resume::Resume>), AppError> {
    let provider = if provider == "codex" {
        mash_model::provider::Provider::Codex
    } else {
        mash_model::provider::Provider::ClaudeCode
    };
    let mut stamp = mash_silver::source_stamp_for(&mash_silver::SourceIdentity::file(path))?;
    let (parsed, kept) = mash_silver::resume::parse(path, provider, &mut stamp, kept)?;
    let chat = parsed
        .chat
        .ok_or_else(|| AppError::usage("the file holds no chat"))?;
    Ok((chat, kept))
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
    write(lines.len() - drop.min(lines.len()))?;
    // Two clients read the earlier file twice: once whole, once with its
    // base, which leaves each message's sent digest and the parse to resume.
    let mut clients = Vec::new();
    for name in ["before", "after"] {
        let mut queue = Queue::open(&scratch.path().join(name), "measure")?;
        let (parsed, kept) = read(&copy, provider, None)?;
        send(&mut queue, parsed, "first", true)?;
        let (parsed, kept) = read(&copy, provider, kept)?;
        send(&mut queue, parsed, "again", false)?;
        clients.push((queue, kept));
    }
    write(lines.len())?;
    let mut report = Vec::new();
    for (name, (mut queue, kept)) in ["before", "after"].into_iter().zip(clients) {
        // The client before this change kept neither.
        let kept = if name == "before" {
            let _ = kept;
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
            kept
        };
        // The client keeps its parse in a file between passes.
        let file = scratch.path().join(format!("{name}-parse.json"));
        std::fs::write(
            &file,
            serde_json::to_vec(&kept).map_err(|_| AppError::internal("encode"))?,
        )
        .map_err(AppError::io)?;
        let started = std::time::Instant::now();
        let kept: Option<mash_silver::resume::Resume> =
            serde_json::from_slice(&std::fs::read(&file).map_err(AppError::io)?)
                .map_err(|_| AppError::internal("decode"))?;
        let (parsed, next) = read(&copy, provider, kept)?;
        std::fs::write(
            &file,
            serde_json::to_vec(&next).map_err(|_| AppError::internal("encode"))?,
        )
        .map_err(AppError::io)?;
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
