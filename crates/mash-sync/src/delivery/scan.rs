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
    // A delta left over from an interrupted pass is sent whole when this
    // pass reads its source: its checkpoint did not advance.
    queue.take_rejected_delta();
    let cutoff = discovery::cutoff_modified_ns(SystemTime::now(), options.since_days)?;
    let recipe = recipe(&policy)?;
    let mut summary = Summary::default();
    for (provider, roots) in options.providers {
        let scan = identity()?;
        let scan_roots = roots.clone();
        let authoritative = options.roots_are_authoritative;
        let mut discovered = crate::blocking(move || {
            discovery::discover_history_files(provider, &scan_roots, authoritative)
        })
        .await?;
        // Of a store shared by several sessions, a pass of named sessions
        // reads only those; it removes nothing, so the rest stay as they are.
        discovered
            .sources
            .retain(|source| options.reach.reads(source));
        let layout = discovery::source_layout(&discovered.sources);
        let prune_inbox_reports = provider == crate::provider::Provider::Custom
            && discovered.complete
            && !matches!(options.reach, discovery::Reach::Sessions(_));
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
                selection: options.reach.selection(),
                interpretation_version: mash_silver::certificate::interpretation_version(provider),
            },
        )
        .await?;
        queue = drain(config, queue).await?;
        // Unchanged sources are observed in batches when the service takes
        // them; each one alone costs a durable job here and a transaction there.
        let batched = speaks_protocol_2(config);
        let mut observed = Vec::new();
        let mut inbox_reports = super::inbox::Reports::default();
        for history in discovered.sources {
            let (returned, outcome) = read(
                queue, provider, &history, &scan, cutoff, &recipe, &policy, batched, false,
            )
            .await?;
            queue = returned;
            let mut outcome = outcome;
            if let Some(observation) = outcome.observation.clone() {
                observed.push(observation);
            }
            if observed.len() == MAX_OBSERVATIONS {
                queue = observe(queue, &scan, std::mem::take(&mut observed)).await?;
            }
            if outcome.enqueued {
                queue = drain(config, queue).await?;
                // The service no longer holds what the delta continued:
                // send the whole source now, in this pass and scan.
                if queue.take_rejected_delta().is_some() {
                    let (returned, whole) = read(
                        queue, provider, &history, &scan, cutoff, &recipe, &policy, batched, true,
                    )
                    .await?;
                    queue = drain(config, returned).await?;
                    outcome = whole;
                }
            }
            summary.scanned_sources += u64::from(outcome.state != SourceState::Skipped);
            summary.uploaded_sources += u64::from(outcome.state == SourceState::Uploaded);
            summary.unchanged_sources += u64::from(outcome.state == SourceState::Unchanged);
            summary.rejected_sources += u64::from(outcome.state == SourceState::Rejected);
            summary.malformed_records += outcome.malformed;
            if provider == crate::provider::Provider::Custom {
                inbox_reports.observe(&history, outcome.exporter_error.take());
            }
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
        queue = command(queue, Command::FinishScan { scan, complete }).await?;
        queue = drain(config, queue).await?;
        queue = inbox_reports.finish(queue, prune_inbox_reports).await?;
    }
    completed(queue, summary).await
}

/// Report only the revision acknowledged by the durable queue, then release it.
async fn completed(queue: Queue, mut summary: Summary) -> Result<Summary, AppError> {
    summary.history_revision = queue.delivery.history_revision;
    crate::blocking(move || {
        drop(queue);
        Ok(())
    })
    .await?;
    Ok(summary)
}

#[expect(
    clippy::too_many_arguments,
    reason = "one source's read takes the pass's settings as they are, side by side"
)]
async fn read(
    mut queue: Queue,
    provider: crate::provider::Provider,
    history: &HistorySource,
    scan: &str,
    cutoff: Option<i64>,
    recipe: &str,
    policy: &Policy,
    batched: bool,
    whole: bool,
) -> Result<(Queue, Outcome), AppError> {
    let history = history.clone();
    let scan = scan.to_owned();
    let recipe = recipe.to_owned();
    let policy = policy.clone();
    crate::blocking(move || {
        let result = capture_one(
            &mut queue, provider, &history, &scan, cutoff, &recipe, &policy, batched, whole,
        )?;
        Ok((queue, result))
    })
    .await
}

async fn command(mut queue: Queue, command: Command) -> Result<Queue, AppError> {
    crate::blocking(move || {
        queue.enqueue([Ok(command)], None)?;
        Ok(queue)
    })
    .await
}

/// Queue one batch of unchanged sources; the next drain sends it.
async fn observe(queue: Queue, scan: &str, sources: Vec<Observation>) -> Result<Queue, AppError> {
    let scan = scan.to_owned();
    command(queue, Command::ObserveSources { scan, sources }).await
}

/// Whether the service has said it speaks protocol 2, which takes
/// `ObserveSources` and source deltas. A service that has not said which
/// protocol it speaks is sent single observations and whole sources, which
/// every service takes.
fn speaks_protocol_2(config: &SharedConfig) -> bool {
    crate::shared::client::window::observed(&config.api_url)
        .is_some_and(|service| service.protocol >= OBSERVATION_BATCHES_AND_DELTAS)
}

/// The protocol that added `ObserveSources` and `BeginSource`'s `base`.
const OBSERVATION_BATCHES_AND_DELTAS: u32 = 2;

#[derive(Default)]
struct Outcome {
    state: SourceState,
    malformed: u64,
    issue: Option<mash_silver::diagnostics::RecordIssue>,
    exporter_error: Option<String>,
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
    whole: bool,
) -> Result<Outcome, AppError> {
    let source = Source::from_native(provider, &history.identity);
    let mut native = history.stamp()?;
    if cutoff.is_some_and(|cutoff| native.activity_ns.unwrap_or(native.modified_ns) < cutoff)
        && !queue.needs_reinterpretation(&source, recipe)?
    {
        return Ok(Outcome::default());
    }
    let mut outcome = Outcome::default();
    let current = stamp(provider, &native, recipe)?;
    if !policy.reread && queue.checkpoint_matches(&source, &current)? {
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
            Some(&Checkpoint {
                source,
                stamp: current,
            }),
        )?;
        return Ok(outcome);
    }
    outcome.enqueued = true;
    // A Claude Code or Codex file is read from where its last read stopped.
    let result = if mash_silver::resume::applies(history, provider) {
        let kept = queue.kept(&source);
        mash_silver::resume::parse_with_retries(history, &mut native, provider, &kept)
    } else {
        mash_silver::parse_source_with_retries(history, &mut native, Parser::Native(provider))
    };
    let (parsed, exporter_error) = super::inbox::diagnose(result, provider, history)?;
    outcome.exporter_error = exporter_error;
    native.verify(&history.identity)?;
    let current = stamp(provider, &native, recipe)?;
    outcome.malformed = parsed.malformed_records;
    outcome.issue = parsed.first_record_issue;
    match parsed.chat {
        Some(chat) => {
            // `batched` also says the service takes deltas.
            let base = if whole || policy.reread || !batched {
                None
            } else {
                queue
                    .base(&source)
                    .filter(|base| base.compatible(provider, recipe))
            };
            capture::enqueue(
                queue,
                scan.into(),
                identity()?,
                chat,
                current,
                capture::Reading {
                    attachments: policy.attachments.clone(),
                    policy: policy.redaction,
                    recipe: recipe.to_owned(),
                    base,
                },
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

fn recipe(policy: &Policy) -> Result<String, AppError> {
    let input = serde_json::to_vec(&(policy.redaction.enabled(), &policy.attachments))
        .map_err(|_| AppError::internal("could not encode ingestion policy"))?;
    Ok(format!("{}:", blake3::hash(&input).to_hex()))
}

fn stamp(
    provider: crate::provider::Provider,
    native: &SourceStamp,
    recipe: &str,
) -> Result<Stamp, AppError> {
    let mut stamp = Stamp::from_native(provider, native)?;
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
