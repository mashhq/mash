//! Reading a long native session that grew, whole and from where the last
//! read stopped, with a check that both give the same chat (GitHub #351).
//! Reads a Claude Code or Codex JSONL file without changing it: a private
//! copy without its last records stands for the earlier file, then the copy
//! is completed. Prints sizes and times only; caches stay in the private copy.
//!
//! `resume_measure claude|codex PATH RECORDS_TO_DROP`
use mash_ingest::resume;
use mash_model::AppError;
use mash_model::provider::Provider;
use std::io::{BufRead, Write};

fn main() {
    if let Err(error) = run() {
        eprintln!("measurement failed: {:?}", error.error.kind);
        std::process::exit(1);
    }
}

/// Everything a parse says that a delta would send, as one digest.
fn digest(parsed: &mash_ingest::ParsedFile) -> Result<String, AppError> {
    let mut hasher = blake3::Hasher::new();
    if let Some(chat) = &parsed.chat {
        hasher.update(chat.id.as_bytes());
        hasher.update(
            format!(
                "{:?}{:?}{:?}{:?}",
                chat.title, chat.project, chat.created_at, chat.updated_at
            )
            .as_bytes(),
        );
        hasher.update(
            &serde_json::to_vec(&chat.claude_lineage).map_err(|_| AppError::internal("encode"))?,
        );
        for message in chat.messages.rows()? {
            hasher.update(
                &serde_json::to_vec(message?.as_ref()).map_err(|_| AppError::internal("encode"))?,
            );
        }
    }
    Ok(hasher.finalize().to_hex().to_string())
}

fn run() -> Result<(), AppError> {
    let arguments: Vec<String> = std::env::args().collect();
    let [_, provider, path, drop] = arguments.as_slice() else {
        return Err(AppError::usage(
            "resume_measure claude|codex PATH RECORDS_TO_DROP",
        ));
    };
    let provider = if provider == "codex" {
        Provider::Codex
    } else {
        Provider::ClaudeCode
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
    let mut file = std::fs::File::create(&copy).map_err(AppError::io)?;
    let earlier = lines.len() - drop.min(lines.len());
    for line in &lines[..earlier] {
        writeln!(file, "{line}").map_err(AppError::io)?;
    }
    file.sync_all().map_err(AppError::io)?;
    let mut stamp = mash_ingest::source_stamp_for(&mash_ingest::SourceIdentity::file(&copy))?;
    let kept = resume::Kept {
        manifest: scratch.path().join("manifest.json"),
        log: scratch.path().join("log.jsonl"),
    };
    let (_, first) = resume::parse(&copy, provider, &mut stamp, &kept)?;
    for line in &lines[earlier..] {
        writeln!(file, "{line}").map_err(AppError::io)?;
    }
    file.sync_all().map_err(AppError::io)?;
    let started = std::time::Instant::now();
    let mut stamp = mash_ingest::source_stamp_for(&mash_ingest::SourceIdentity::file(&copy))?;
    let (resumed, read) = resume::parse(&copy, provider, &mut stamp, &kept)?;
    let resumed_ms = started.elapsed().as_millis();
    let started = std::time::Instant::now();
    let whole =
        mash_ingest::Parser::Custom(match provider {
            Provider::ClaudeCode => {
                |source: &mash_ingest::HistorySource| {
                    mash_ingest::parsers::parse_claude(&source.identity.path)
                }
            }
            Provider::Codex => {
                |source: &mash_ingest::HistorySource| {
                    mash_ingest::parsers::parse_codex(&source.identity.path)
                }
            }
            _ => {
                return Err(AppError::usage(
                    "whole-read comparison covers the Claude and Codex JSONL parsers",
                ))
            }
        })
        .parse(&mash_ingest::HistorySource::file(&copy))?;
    let whole_ms = started.elapsed().as_millis();
    let size = std::fs::metadata(&copy).map_err(AppError::io)?.len();
    if digest(&resumed)? != digest(&whole)? {
        return Err(AppError::internal("resumed and whole reads differ"));
    }
    println!(
        "{} records, {} MB: whole read {whole_ms} ms, resumed after {earlier} records {resumed_ms} ms; initial cache {} bytes; appended cache {} bytes; resumed {}; same chat: true",
        lines.len(),
        size / 1_000_000,
        first.kept_bytes,
        read.kept_bytes,
        read.resumed,
    );
    Ok(())
}
