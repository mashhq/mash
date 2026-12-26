//! One source's read in three steps. Deciding whether it needs reading and
//! queueing what it left take the upload queue, its one writer; parsing it
//! takes only the source's file and its own parse cache, so several sources
//! may be parsed at once while the queue stays with the pass.
use super::{Checkpoint, Queue, Scan, capture};
use crate::{AppError, provider::Provider};
use mash_ingest::{
    HistorySource, ParsedFile, SourceStamp,
    ingestion::{Command, Observation, Source, Stamp},
};
use mash_model::file_lock::FileLock;
use std::sync::Arc;

/// What a pass does with one source, decided with the queue.
pub(super) enum Planned {
    /// Nothing to parse: skipped for its age, or unchanged.
    Done(Outcome),
    Parse(Box<Parse>),
}

/// A source to parse, away from the queue.
pub(super) struct Parse {
    history: HistorySource,
    provider: Provider,
    source: Source,
    native: SourceStamp,
    kept: Option<mash_ingest::resume::Kept>,
    /// The queue's writer lock, held until the parse ends, so no other
    /// ingestion client can write this source's parse cache meanwhile.
    _writer: Arc<FileLock>,
}

/// What parsing a source left for the queue.
pub(super) struct Parsed {
    provider: Provider,
    source: Source,
    native: SourceStamp,
    file: ParsedFile,
    exporter_error: Option<String>,
}

#[derive(Default)]
pub(super) struct Outcome {
    pub(super) state: SourceState,
    pub(super) malformed: u64,
    pub(super) issue: Option<mash_ingest::diagnostics::RecordIssue>,
    pub(super) exporter_error: Option<String>,
    /// An unchanged source for the scan's next observation batch.
    pub(super) observation: Option<Observation>,
    /// Whether this source queued a command to send now.
    pub(super) enqueued: bool,
}

#[derive(Default, PartialEq, Eq)]
pub(super) enum SourceState {
    #[default]
    Skipped,
    Uploaded,
    Unchanged,
    Rejected,
}

/// Read one source start to finish: decide, parse and queue.
pub(super) fn capture_one(
    queue: &mut Queue,
    provider: Provider,
    history: &HistorySource,
    scan: &Scan,
    whole: bool,
) -> Result<Outcome, AppError> {
    match plan(queue, provider, history, scan)? {
        Planned::Done(outcome) => Ok(outcome),
        Planned::Parse(parse) => finish(queue, parse.run()?, scan, whole),
    }
}

/// Decide, with the queue, whether `history` needs parsing. An unchanged
/// source is observed here.
pub(super) fn plan(
    queue: &mut Queue,
    provider: Provider,
    history: &HistorySource,
    scan: &Scan,
) -> Result<Planned, AppError> {
    let source = Source::from_native(provider, &history.identity);
    let native = history.stamp()?;
    if scan
        .cutoff
        .is_some_and(|cutoff| native.activity_ns.unwrap_or(native.modified_ns) < cutoff)
        && !queue.needs_reinterpretation(&source, &scan.recipe)?
    {
        return Ok(Planned::Done(Outcome::default()));
    }
    let current = stamp(provider, &native, &scan.recipe)?;
    if !scan.policy.reread && queue.checkpoint_matches(&source, &current)? {
        let mut outcome = Outcome {
            state: SourceState::Unchanged,
            ..Outcome::default()
        };
        if scan.batched {
            // Its checkpoint already holds this stamp: nothing to record.
            outcome.observation = Some(Observation {
                source,
                stamp: current,
            });
            return Ok(Planned::Done(outcome));
        }
        outcome.enqueued = true;
        queue.enqueue(
            [Ok(Command::ObserveSource {
                scan: scan.id.clone(),
                source: source.clone(),
                stamp: current.clone(),
            })],
            Some(&Checkpoint {
                source,
                stamp: current,
            }),
        )?;
        return Ok(Planned::Done(outcome));
    }
    // A Claude Code or Codex file is read from where its last read stopped.
    let kept = mash_ingest::resume::applies(history, provider).then(|| queue.kept(&source));
    Ok(Planned::Parse(Box::new(Parse {
        history: history.clone(),
        provider,
        source,
        native,
        kept,
        _writer: queue.writer(),
    })))
}

impl Parse {
    /// Parse the source and check it did not change while it was read.
    pub(super) fn run(self) -> Result<Parsed, AppError> {
        let Self {
            history,
            provider,
            source,
            mut native,
            kept,
            _writer,
        } = self;
        let result = read_legacy_source(provider, &history, &mut native, kept.as_ref());
        let (file, exporter_error) = super::super::inbox::diagnose(result, provider, &history)?;
        native.verify(&history.identity)?;
        Ok(Parsed {
            provider,
            source,
            native,
            file,
            exporter_error,
        })
    }
}

fn read_legacy_source(
    provider: Provider,
    history: &HistorySource,
    stamp: &mut SourceStamp,
    kept: Option<&mash_ingest::resume::Kept>,
) -> Result<ParsedFile, AppError> {
    if provider == Provider::Custom {
        return mash_ingest::inbox::parse_with_retries(history, stamp, kept);
    }
    #[cfg(test)]
    return match kept {
        Some(kept) => mash_ingest::resume::parse_with_retries(history, stamp, provider, kept),
        None => mash_ingest::parse_source_with_retries(
            history,
            stamp,
            mash_ingest::Parser::Custom(match provider {
                Provider::ClaudeCode => |source: &mash_ingest::HistorySource| {
                    mash_ingest::parsers::parse_claude(&source.identity.path)
                },
                Provider::Codex => |source: &mash_ingest::HistorySource| {
                    mash_ingest::parsers::parse_codex(&source.identity.path)
                },
                _ => |_: &mash_ingest::HistorySource| {
                    Err(AppError::internal(
                        "provider is read by the Python connectors, not in-process",
                    ))
                },
            }),
        ),
    };
    #[cfg(not(test))]
    Err(AppError::internal(
        "legacy parsing is only available for the custom inbox",
    ))
}

/// Queue what parsing the source left: its chat, its removal or its
/// rejection. `whole` sends the whole source, not a delta.
pub(super) fn finish(
    queue: &mut Queue,
    parsed: Parsed,
    scan: &Scan,
    whole: bool,
) -> Result<Outcome, AppError> {
    let Parsed {
        provider,
        source,
        native,
        file,
        exporter_error,
        ..
    } = parsed;
    let current = stamp(provider, &native, &scan.recipe)?;
    let mut outcome = Outcome {
        enqueued: true,
        exporter_error,
        malformed: file.malformed_records,
        issue: file.first_record_issue,
        ..Outcome::default()
    };
    match file.chat {
        Some(chat) => {
            // `batched` also says the service takes deltas.
            let base = if whole || scan.policy.reread || !scan.batched {
                None
            } else {
                queue
                    .base(&source)
                    .filter(|base| base.compatible(provider, &scan.recipe))
            };
            capture::enqueue(
                queue,
                scan.id.clone(),
                super::identity()?,
                chat,
                current,
                capture::Reading {
                    attachments: scan.policy.attachments.clone(),
                    policy: scan.policy.redaction,
                    recipe: scan.recipe.clone(),
                    base,
                },
            )?;
            outcome.state = SourceState::Uploaded;
        }
        None if outcome.malformed > 0 || outcome.issue.is_some() => {
            queue.enqueue(
                [Ok(Command::RejectSource {
                    scan: scan.id.clone(),
                    source,
                    stamp: current,
                })],
                None,
            )?;
            outcome.state = SourceState::Rejected;
        }
        None => {
            queue.enqueue(
                [Ok(Command::RemoveSource {
                    scan: scan.id.clone(),
                    source: source.clone(),
                    stamp: current.clone(),
                })],
                Some(&Checkpoint {
                    source,
                    stamp: current,
                }),
            )?;
            outcome.state = SourceState::Uploaded;
        }
    }
    Ok(outcome)
}

/// The stamp a source's checkpoint holds: its agent's interpretation, and
/// the ingestion recipe before the native fingerprint.
fn stamp(provider: Provider, native: &SourceStamp, recipe: &str) -> Result<Stamp, AppError> {
    let mut stamp = Stamp::from_native(provider, native)?;
    stamp.fingerprint = format!("{recipe}{}", stamp.fingerprint);
    Ok(stamp)
}
