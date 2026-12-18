//! Native discovery and parsing feed durable service uploads without canonical local storage.
use super::{Checkpoint, Queue, capture};
use crate::{
    AppError,
    config::{ConfiguredConnector, SharedConfig},
    provider::Provider,
    shared::client::ingestion::drain,
};
use mash_ingest::{
    HistorySource, IndexOptions, discovery,
    ingestion::{Command, MAX_OBSERVATIONS, Observation},
};
use source::{Outcome, Parsed, Planned, Scan, SourceState};
use std::{
    collections::{BTreeMap, VecDeque},
    path::Path,
    sync::Arc,
    time::SystemTime,
};
mod order;
mod process;
mod progress;
mod source;

#[derive(Debug, Default, serde::Serialize)]
pub struct Summary {
    pub scanned_sources: u64,
    pub uploaded_sources: u64,
    pub unchanged_sources: u64,
    pub rejected_sources: u64,
    pub incomplete_scans: u64,
    pub malformed_records: u64,
    pub record_diagnostics: mash_ingest::diagnostics::Diagnostics,
    pub history_revision: u64,
}

#[derive(Clone)]
pub struct Policy {
    pub attachments: crate::attachments::Configuration,
    pub redaction: crate::redaction::Policy,
    pub reread: bool,
    /// Sources parsed at once (`[index] parallel_reads`), at least one.
    pub parallel_reads: usize,
}

/// A source being parsed on a blocking worker, in the order it is queued.
/// Each runs with the pass's tracing context and progress sink, as the
/// pass's other blocking steps do.
type Parsing = tokio::task::JoinHandle<(HistorySource, Result<Parsed, AppError>)>;

pub async fn run(
    config: &SharedConfig,
    directory: &Path,
    options: IndexOptions,
    policy: Policy,
    connectors: Option<&BTreeMap<String, ConfiguredConnector>>,
) -> Result<Summary, AppError> {
    let bundled = crate::blocking(crate::connectors::manifest::bundled).await?;
    let target = super::target(config);
    let directory = directory.to_owned();
    let mut queue = crate::blocking(move || Queue::open(&directory, &target)).await?;
    queue = drain(config, queue).await?;
    let configured = connectors.is_some_and(|connectors| !connectors.is_empty());
    let isolated = crate::blocking({
        let directory = queue.directory.clone();
        move || custom_scans(&directory, configured)
    })
    .await?;
    // A delta left over from an interrupted pass is sent whole when this
    // pass reads its source: its checkpoint did not advance.
    queue.take_rejected_delta();
    let cutoff = discovery::cutoff_modified_ns(SystemTime::now(), options.since_days)?;
    let recipe = recipe(&policy)?;
    let mut summary = Summary::default();
    for (provider, roots) in options.providers {
        let authoritative =
            options.roots_are_authoritative && !(provider == Provider::Custom && isolated);
        let scan = Scan {
            id: identity()?,
            cutoff,
            recipe: recipe.clone(),
            policy: policy.clone(),
            batched: speaks_protocol_2(config),
        };
        if let Some(connector) = bundled
            .iter()
            .find(|connector| provider != Provider::Custom && connector.id == provider.as_str())
        {
            queue = Box::pin(process::run(
                config,
                queue,
                connector,
                process::PassConfig {
                    roots,
                    authoritative,
                    reach: &options.reach,
                    provider,
                    scan,
                },
                &mut summary,
            ))
            .await?;
            continue;
        }
        queue = Box::pin(run_legacy(
            config,
            queue,
            process::PassConfig {
                roots,
                authoritative,
                reach: &options.reach,
                provider,
                scan,
            },
            &mut summary,
        ))
        .await?;
    }
    for (id, connector) in connectors.into_iter().flatten() {
        let package = connector.package.clone();
        let id = id.clone();
        let installed =
            crate::blocking(move || crate::connectors::manifest::configured(&id, &package)).await?;
        queue = Box::pin(process::run(
            config,
            queue,
            &installed,
            process::PassConfig {
                roots: connector.roots.clone(),
                // The service currently scopes authoritative scans by provider, so
                // a custom scan cannot prune other exporters' contributions.
                authoritative: false,
                reach: &options.reach,
                provider: Provider::Custom,
                scan: Scan {
                    id: identity()?,
                    cutoff,
                    recipe: recipe.clone(),
                    policy: policy.clone(),
                    batched: speaks_protocol_2(config),
                },
            },
            &mut summary,
        ))
        .await?;
    }
    completed(queue, summary).await
}

fn custom_scans(directory: &Path, configured: bool) -> Result<bool, AppError> {
    let marker = directory.join("custom-connectors");
    if marker.try_exists().map_err(AppError::io)? {
        return Ok(true);
    }
    if configured {
        // Record this before any pipe contribution can reach the service. An
        // inbox scan must not prune such contributions after a config edit.
        mash_model::platform::durable::replace(&marker, b"1\n").map_err(AppError::io)?;
    }
    Ok(configured)
}

async fn run_legacy(
    config: &SharedConfig,
    mut queue: Queue,
    pass: process::PassConfig<'_>,
    summary: &mut Summary,
) -> Result<Queue, AppError> {
    let process::PassConfig {
        roots,
        authoritative,
        reach,
        provider,
        scan,
    } = pass;
    let scan_id = scan.id.clone();
    let cutoff = scan.cutoff;
    let scan_roots = roots.clone();
    let reach = reach.clone();
    let selection = reach.selection();
    let prune = !matches!(reach, discovery::Reach::Sessions(_));
    let discovered = crate::blocking(move || {
        let mut discovered =
            discovery::discover_history_files(provider, &scan_roots, authoritative)?;
        // Of a store shared by several sessions, a pass of named sessions
        // reads only those; it removes nothing, so the rest stay as they are.
        discovered
            .sources
            .retain(|source| reach.reads(provider, source));
        let layout = discovery::source_layout(&discovered.sources);
        let sources = order::recent_first(discovered.sources);
        Ok((sources, discovered.complete, layout))
    })
    .await?;
    let (sources, discovered_complete, layout) = discovered;
    if !prune && sources.is_empty() {
        return Ok(queue);
    }
    let prune_inbox_reports =
        provider == crate::provider::Provider::Custom && discovered_complete && prune;
    let mut pass = Pass {
        provider,
        scan: Arc::new(scan),
        complete: discovered_complete,
        observed: Vec::new(),
        inbox_reports: super::inbox::Reports::default(),
        progress: progress::Sources::start(std::time::Instant::now(), sources.len() as u64),
    };
    queue = command(
        queue,
        Command::StartScan {
            scan: scan_id.clone(),
            provider,
            authoritative,
            cutoff_modified_ns: cutoff,
            selection,
            interpretation_version: mash_ingest::certificate::interpretation_version(provider),
        },
    )
    .await?;
    queue = drain(config, queue).await?;
    // Boxed: the pass's reading is the largest part of the indexing future.
    queue = Box::pin(pass.read(config, queue, sources, summary)).await?;
    let Pass {
        mut complete,
        observed,
        inbox_reports,
        ..
    } = pass;
    if authoritative {
        complete &= crate::blocking(move || {
            Ok(discovery::verify_authoritative_discovery(provider, &roots, &layout).is_ok())
        })
        .await?;
    }
    summary.incomplete_scans += u64::from(!complete);
    if !observed.is_empty() {
        queue = observe(queue, &scan_id, observed).await?;
    }
    queue = command(
        queue,
        Command::FinishScan {
            scan: scan_id,
            complete,
        },
    )
    .await?;
    queue = drain(config, queue).await?;
    inbox_reports.finish(queue, prune_inbox_reports).await
}

/// One agent's scan as it reads its sources.
struct Pass {
    provider: crate::provider::Provider,
    scan: Arc<Scan>,
    complete: bool,
    /// Unchanged sources for the next observation batch: each one alone
    /// costs a durable job here and a transaction there.
    observed: Vec<Observation>,
    inbox_reports: super::inbox::Reports,
    progress: progress::Sources,
}

impl Pass {
    /// Read `sources` in their order, parsing up to `parallel_reads` of them
    /// at once. Only this pass touches the queue: it decides which sources
    /// need parsing and queues what each parse left, in the same order.
    async fn read(
        &mut self,
        config: &SharedConfig,
        mut queue: Queue,
        sources: Vec<HistorySource>,
        summary: &mut Summary,
    ) -> Result<Queue, AppError> {
        let width = self.scan.policy.parallel_reads.max(1);
        let mut parsing: VecDeque<Parsing> = VecDeque::new();
        let mut sources = sources.into_iter();
        let result = async {
            loop {
                while parsing.len() < width
                    && let Some(history) = sources.next()
                {
                    let (returned, planned) = self.plan(queue, &history).await?;
                    queue = returned;
                    match planned {
                        Planned::Done(outcome) => {
                            queue = self
                                .record(config, queue, &history, outcome, summary)
                                .await?;
                        }
                        Planned::Parse(parse) => {
                            parsing.push_back(mash_search::spawn_blocking(move || {
                                (history, parse.run())
                            }));
                        }
                    }
                }
                let Some(next) = parsing.pop_front() else {
                    return Ok(queue);
                };
                let (history, parsed) = next
                    .await
                    .map_err(|_| AppError::internal("a source's parse stopped"))?;
                let (returned, outcome) = self.finish(queue, parsed?).await?;
                queue = self
                    .record(config, returned, &history, outcome, summary)
                    .await?;
            }
        }
        .await;
        if result.is_err() {
            // No parse outlives the pass that started it.
            for parse in parsing {
                let _ = parse.await;
            }
        }
        result
    }

    async fn plan(
        &self,
        mut queue: Queue,
        history: &HistorySource,
    ) -> Result<(Queue, Planned), AppError> {
        let (provider, scan, history) = (self.provider, self.scan.clone(), history.clone());
        crate::blocking(move || {
            let planned = source::plan(&mut queue, provider, &history, &scan)?;
            Ok((queue, planned))
        })
        .await
    }

    async fn finish(&self, mut queue: Queue, parsed: Parsed) -> Result<(Queue, Outcome), AppError> {
        let scan = self.scan.clone();
        crate::blocking(move || {
            let outcome = source::finish(&mut queue, parsed, &scan, false)?;
            Ok((queue, outcome))
        })
        .await
    }

    /// Count a source's outcome and send what it queued.
    async fn record(
        &mut self,
        config: &SharedConfig,
        mut queue: Queue,
        history: &HistorySource,
        mut outcome: Outcome,
        summary: &mut Summary,
    ) -> Result<Queue, AppError> {
        if let Some(observation) = outcome.observation.take() {
            self.observed.push(observation);
        }
        if self.observed.len() == MAX_OBSERVATIONS {
            queue = observe(queue, &self.scan.id, std::mem::take(&mut self.observed)).await?;
        }
        if outcome.enqueued {
            queue = drain(config, queue).await?;
            // The service no longer holds what the delta continued: send
            // the whole source now, in this pass and scan.
            if queue.take_rejected_delta().is_some() {
                let (provider, scan, history) = (self.provider, self.scan.clone(), history.clone());
                let (returned, whole) = crate::blocking(move || {
                    let whole = source::capture_one(&mut queue, provider, &history, &scan, true)?;
                    Ok((queue, whole))
                })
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
        if self.provider == crate::provider::Provider::Custom {
            self.inbox_reports
                .observe(history, outcome.exporter_error.take());
        }
        if let Some(issue) = outcome.issue {
            summary.record_diagnostics.record(issue);
        }
        self.complete &= outcome.state != SourceState::Rejected;
        self.progress.advance();
        Ok(queue)
    }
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

fn recipe(policy: &Policy) -> Result<String, AppError> {
    let input = serde_json::to_vec(&(policy.redaction.enabled(), &policy.attachments))
        .map_err(|_| AppError::internal("could not encode ingestion policy"))?;
    Ok(format!("{}:", blake3::hash(&input).to_hex()))
}

fn identity() -> Result<String, AppError> {
    let mut bytes = [0; 32];
    getrandom::fill(&mut bytes)
        .map_err(|_| AppError::internal("could not create upload identity"))?;
    Ok(blake3::hash(&bytes).to_hex().to_string())
}

#[cfg(test)]
mod tests;
