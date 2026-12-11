//! Native discovery and parsing feed durable service uploads without canonical local storage.
use super::{Checkpoint, Queue, capture};
use crate::{AppError, config::SharedConfig, shared::client::ingestion::drain};
use mash_silver::{
    HistorySource, IndexOptions, Parser, SourceStamp, discovery,
    ingestion::{Command, MAX_OBSERVATIONS, Observation, Source, Stamp},
};
use std::{path::Path, time::SystemTime};

mod progress;

#[derive(Debug, Default, serde::Serialize)]
pub struct Summary {
    pub scanned_sources: u64,
    pub uploaded_sources: u64,
    pub unchanged_sources: u64,
    pub rejected_sources: u64,
    pub incomplete_scans: u64,
    pub malformed_records: u64,
    pub record_diagnostics: mash_silver::diagnostics::Diagnostics,
    pub history_revision: u64,
}

#[derive(Clone)]
pub struct Policy {
    pub attachments: crate::attachments::Configuration,
    pub redaction: crate::redaction::Policy,
    pub reread: bool,
}

pub async fn run(
    config: &SharedConfig,
    directory: &Path,
    options: IndexOptions,
    policy: Policy,
) -> Result<Summary, AppError> {
    let target = super::target(config);
    let directory = directory.to_owned();
    let mut queue = crate::blocking(move || Queue::open(&directory, &target)).await?;
    queue = drain(config, queue).await?;
    let cutoff = discovery::cutoff_modified_ns(SystemTime::now(), options.since_days)?;
    let recipe = recipe(&policy)?;
    let mut summary = Summary::default();
    for (provider, roots) in options.providers {
        let scan = identity()?;
        let scan_roots = roots.clone();
        let authoritative = options.roots_are_authoritative;
        let discovered = crate::blocking(move || {
            discovery::discover_history_files(provider, &scan_roots, authoritative)
        })
        .await?;
        let layout = discovery::source_layout(&discovered.sources);
        let mut complete = discovered.complete;
        let mut progress =
            progress::Sources::start(std::time::Instant::now(), discovered.sources.len() as u64);
        queue = command(
            queue,
            Command::StartScan {
                scan: scan.clone(),
                provider,
                authoritative,
                cutoff_modified_ns: cutoff,
                interpretation_version: mash_silver::certificate::INTERPRETATION_VERSION,
            },
            None,
        )
        .await?;
        queue = drain(config, queue).await?;
        // Unchanged sources are observed in batches when the service takes
        // them; each one alone costs a durable job here and a transaction there.
        let batched = observes_in_batches(config);
        let mut observed = Vec::new();
        for history in discovered.sources {
            let scanning = scan.clone();
            let policy = policy.clone();
            let recipe = recipe.clone();
            let (returned, outcome) = crate::blocking(move || {
                let result = capture_one(
                    &mut queue, provider, &history, &scanning, cutoff, &recipe, &policy, batched,
                )?;
                Ok((queue, result))
            })
            .await?;
            queue = returned;
            if let Some(observation) = outcome.observation.clone() {
                observed.push(observation);
            }
            if observed.len() == MAX_OBSERVATIONS {
                queue = observe(queue, &scan, std::mem::take(&mut observed)).await?;
            }
            if outcome.enqueued {
                queue = drain(config, queue).await?;
            }
            summary.scanned_sources += u64::from(outcome.state != SourceState::Skipped);
            summary.uploaded_sources += u64::from(outcome.state == SourceState::Uploaded);
            summary.unchanged_sources += u64::from(outcome.state == SourceState::Unchanged);
            summary.rejected_sources += u64::from(outcome.state == SourceState::Rejected);
            summary.malformed_records += outcome.malformed;
            if let Some(issue) = outcome.issue {
                summary.record_diagnostics.record(issue);
            }
            complete &= outcome.state != SourceState::Rejected;
            progress.advance();
        }
        if authoritative {
            complete &= crate::blocking(move || {
                Ok(discovery::verify_authoritative_discovery(provider, &roots, &layout).is_ok())
            })
            .await?;
        }
        summary.incomplete_scans += u64::from(!complete);
        if !observed.is_empty() {
            queue = observe(queue, &scan, observed).await?;
        }
        queue = command(queue, Command::FinishScan { scan, complete }, None).await?;
        queue = drain(config, queue).await?;
    }
    let (queue, pending) = crate::blocking(move || {
        let status = super::inspect(&queue.directory)?
            .ok_or_else(|| AppError::internal("upload queue disappeared"))?;
        Ok((queue, status))
    })
    .await?;
    summary.history_revision = pending.history_revision;
    drop(queue);
    Ok(summary)
}

async fn command(
    mut queue: Queue,
    command: Command,
    checkpoint: Option<Checkpoint>,
) -> Result<Queue, AppError> {
    crate::blocking(move || {
        queue.enqueue([Ok(command)], checkpoint)?;
        Ok(queue)
    })
    .await
}

/// Queue one batch of unchanged sources; the next drain sends it.
async fn observe(queue: Queue, scan: &str, sources: Vec<Observation>) -> Result<Queue, AppError> {
    let scan = scan.to_owned();
    command(queue, Command::ObserveSources { scan, sources }, None).await
}

/// Whether the service has said it takes `ObserveSources` (protocol 2). A
/// service that has not said which protocol it speaks is sent single
/// observations, which every service takes.
fn observes_in_batches(config: &SharedConfig) -> bool {
    crate::shared::client::window::observed(&config.api_url)
        .is_some_and(|service| service.protocol >= OBSERVATION_BATCHES)
}

/// The protocol that added `ObserveSources`.
const OBSERVATION_BATCHES: u32 = 2;

#[derive(Default)]
struct Outcome {
    state: SourceState,
    malformed: u64,
    issue: Option<mash_silver::diagnostics::RecordIssue>,
    /// An unchanged source for the scan's next observation batch.
    observation: Option<Observation>,
    /// Whether this source queued a command to send now.
    enqueued: bool,
}

#[derive(Default, PartialEq, Eq)]
enum SourceState {
    #[default]
    Skipped,
    Uploaded,
    Unchanged,
    Rejected,
}

#[expect(
    clippy::too_many_arguments,
    reason = "one source's read takes the pass's settings as they are, side by side"
)]
fn capture_one(
    queue: &mut Queue,
    provider: crate::provider::Provider,
    history: &HistorySource,
    scan: &str,
    cutoff: Option<i64>,
    recipe: &str,
    policy: &Policy,
    batched: bool,
) -> Result<Outcome, AppError> {
    let source = Source::from_native(provider, &history.identity);
    let mut native = history.stamp()?;
    if cutoff.is_some_and(|cutoff| native.activity_ns.unwrap_or(native.modified_ns) < cutoff)
        && !queue.needs_reinterpretation(&source, recipe)
    {
        return Ok(Outcome::default());
    }
    let mut outcome = Outcome::default();
    let current = stamp(&native, recipe)?;
    if !policy.reread && queue.checkpoint_matches(&source, &current) {
        outcome.state = SourceState::Unchanged;
        if batched {
            // Its checkpoint already holds this stamp: nothing to record.
            outcome.observation = Some(Observation {
                source,
                stamp: current,
            });
            return Ok(outcome);
        }
        outcome.enqueued = true;
        queue.enqueue(
            [Ok(Command::ObserveSource {
                scan: scan.into(),
                source: source.clone(),
                stamp: current.clone(),
            })],
            Some(Checkpoint {
                source,
                stamp: current,
            }),
        )?;
        return Ok(outcome);
    }
    outcome.enqueued = true;
    let parsed =
        mash_silver::parse_source_with_retries(history, &mut native, Parser::Native(provider))?;
    native.verify(&history.identity)?;
    let current = stamp(&native, recipe)?;
    outcome.malformed = parsed.malformed_records;
    outcome.issue = parsed.first_record_issue;
    match parsed.chat {
        Some(chat) => {
            capture::enqueue(
                queue,
                scan.into(),
                identity()?,
                chat,
                current,
                policy.attachments.clone(),
                policy.redaction,
            )?;
            outcome.state = SourceState::Uploaded;
        }
        None if outcome.malformed > 0 || outcome.issue.is_some() => {
            queue.enqueue(
                [Ok(Command::RejectSource {
                    scan: scan.into(),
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
                    scan: scan.into(),
                    source: source.clone(),
                    stamp: current.clone(),
                })],
                Some(Checkpoint {
                    source,
                    stamp: current,
                }),
            )?;
            outcome.state = SourceState::Uploaded;
        }
    }
    Ok(outcome)
}

fn recipe(policy: &Policy) -> Result<String, AppError> {
    let input = serde_json::to_vec(&(policy.redaction.enabled(), &policy.attachments))
        .map_err(|_| AppError::internal("could not encode ingestion policy"))?;
    Ok(format!("{}:", blake3::hash(&input).to_hex()))
}

fn stamp(native: &SourceStamp, recipe: &str) -> Result<Stamp, AppError> {
    let mut stamp = Stamp::from_native(native)?;
    stamp.fingerprint = format!("{recipe}{}", stamp.fingerprint);
    Ok(stamp)
}

fn identity() -> Result<String, AppError> {
    let mut bytes = [0; 32];
    getrandom::fill(&mut bytes)
        .map_err(|_| AppError::internal("could not create upload identity"))?;
    Ok(blake3::hash(&bytes).to_hex().to_string())
}

#[cfg(test)]
mod tests;
