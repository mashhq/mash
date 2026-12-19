//! Index history emitted by a shipped connector without reading its source in Mash.

use super::{Checkpoint, Queue, Scan, Summary, capture, command, identity, observe, progress};
use crate::{
    AppError,
    config::{LegacyInbox, SharedConfig},
    connectors::{Discovery, Process, ScanError, manifest::Connector, pool::Lease, report},
    provider::Provider,
    shared::client::ingestion::drain,
};
use mash_ingest::{
    connector,
    discovery::Reach,
    ingestion::{Command, MAX_OBSERVATIONS, Observation, Source, Stamp},
};
use std::{collections::BTreeSet, path::PathBuf, time::Instant};

mod custom;
mod read;
use read::{Outcome, capture_source};
#[cfg(all(test, unix))]
mod tests;

pub(super) struct PassConfig<'a> {
    pub roots: Vec<PathBuf>,
    pub authoritative: bool,
    pub reach: &'a Reach,
    pub provider: Provider,
    pub legacy_inbox: Option<&'a LegacyInbox>,
    pub scan: Scan,
}

pub(super) async fn run(
    config: &SharedConfig,
    queue: Queue,
    connector: &Connector,
    pass: PassConfig<'_>,
    summary: &mut Summary,
) -> Result<Queue, AppError> {
    let incomplete = summary.incomplete_scans;
    let failures = summary.connector_failures.len();
    let uploaded = summary.uploaded_sources;
    let queue = scan(config, queue, connector, pass, summary).await?;
    let state = match summary.connector_failures.get(failures) {
        Some(failure) => report::Scan::Failed {
            reason: failure.reason.chars().take(1024).collect(),
        },
        None if summary.incomplete_scans > incomplete => report::Scan::Incomplete,
        None => report::Scan::Complete,
    };
    let read = summary.uploaded_sources > uploaded;
    let id = connector.id.clone();
    crate::blocking(move || {
        if let Err(error) = report::record(&queue.directory, &id, state, read) {
            tracing::warn!(connector = %id, kind = ?error.error.kind, "could not save connector report");
        }
        Ok(queue)
    })
    .await
}

async fn scan(
    config: &SharedConfig,
    mut queue: Queue,
    connector: &Connector,
    pass: PassConfig<'_>,
    summary: &mut Summary,
) -> Result<Queue, AppError> {
    let PassConfig {
        roots,
        authoritative,
        reach,
        provider,
        legacy_inbox,
        scan,
    } = pass;
    let custom = (provider == Provider::Custom).then_some(custom::Identity {
        exporter: &connector.id,
        legacy: legacy_inbox,
    });
    let sessions = match reach {
        Reach::Sessions(sessions) => Some(sessions.clone()),
        Reach::Everything | Reach::Recent => None,
    };
    let (mut lease, mut discovered) =
        match discover(connector, roots, authoritative, sessions.clone(), custom).await {
            Ok(opened) => opened,
            Err(error) => {
                summary.incomplete_scans += 1;
                summary.record_connector_failure(&connector.id, error);
                return Ok(queue);
            }
        };
    if sessions.is_some() && discovered.sources.is_empty() {
        if let Err(error) = lease.finish().await {
            summary.incomplete_scans += 1;
            summary.record_connector_failure(&connector.id, error);
        }
        return Ok(queue);
    }
    discovered
        .sources
        .sort_by_key(|source| std::cmp::Reverse(source.activity_ns));
    let initial_keys = keys(&discovered.sources);
    queue = command(
        queue,
        Command::StartScan {
            scan: scan.id.clone(),
            provider,
            authoritative,
            cutoff_modified_ns: scan.cutoff,
            selection: reach.selection(),
            interpretation_version: mash_ingest::certificate::interpretation_version(provider),
        },
    )
    .await?;
    queue = drain(config, queue).await?;
    let Delivered {
        queue,
        observed,
        mut complete,
        mut failure,
    } = Delivery {
        config,
        scan: &scan,
        provider,
        custom,
    }
    .deliver(queue, &mut lease.process, discovered, summary)
    .await?;
    if authoritative && complete && failure.is_none() {
        match lease.process.scan(sessions).await {
            Ok(state) => complete = state.complete && keys(&state.sources) == initial_keys,
            Err(ScanError::Connector(error)) => failure = Some(error),
            Err(ScanError::Discovery(error)) => {
                complete = false;
                summary.record_connector_failure(&connector.id, error);
            }
        }
    }
    if let Some(error) = &failure {
        lease.failed(error);
    } else {
        failure = lease.finish().await.err();
    }
    if let Some(error) = failure {
        complete = false;
        summary.record_connector_failure(&connector.id, error);
    }
    summary.incomplete_scans += u64::from(!complete);
    finish(config, queue, scan.id, observed, complete).await
}

async fn discover(
    connector: &Connector,
    roots: Vec<PathBuf>,
    authoritative: bool,
    sessions: Option<BTreeSet<String>>,
    custom: Option<custom::Identity<'_>>,
) -> Result<(Lease, Discovery), AppError> {
    let mut lease = Lease::open(connector, roots, authoritative).await?;
    let discovered = match lease.process.scan(sessions).await {
        Ok(discovered) => discovered,
        Err(ScanError::Connector(error)) => {
            lease.failed(&error);
            return Err(error);
        }
        Err(ScanError::Discovery(error)) => {
            // A missing root can recover through this subscription.
            lease.retain_subscription();
            return Err(error);
        }
    };
    if discovered
        .sources
        .iter()
        .any(|source| !valid_identity(source, custom))
    {
        let error = AppError::usage("connector returned an invalid source identity");
        lease.failed(&error);
        return Err(error);
    }
    Ok((lease, discovered))
}

async fn finish(
    config: &SharedConfig,
    mut queue: Queue,
    scan_id: String,
    observed: Vec<Observation>,
    complete: bool,
) -> Result<Queue, AppError> {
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
    drain(config, queue).await
}

fn keys(sources: &[connector::Source]) -> BTreeSet<String> {
    sources.iter().map(|source| source.key.clone()).collect()
}

fn valid_identity(source: &connector::Source, custom: Option<custom::Identity<'_>>) -> bool {
    if let Some(custom) = custom {
        !source.revision.is_empty()
            && (custom.legacy.is_none()
                || mash_ingest::inbox::format::identifier(&source.key).is_ok())
    } else {
        source.key.len() == 64 && source.key.bytes().all(|byte| byte.is_ascii_hexdigit())
    }
}

fn stamp(provider: Provider, scan: &Scan, source: &connector::Source) -> Result<Stamp, AppError> {
    Ok(Stamp {
        size_bytes: u64::try_from(source.size_bytes.unwrap_or_default())
            .map_err(|_| AppError::usage("connector returned a negative source size"))?,
        modified_ns: source.activity_ns.unwrap_or_default(),
        fingerprint: format!("{}{}", scan.recipe, source.revision),
        interpretation_version: mash_ingest::certificate::interpretation_version(provider),
    })
}

struct Delivery<'a> {
    config: &'a SharedConfig,
    scan: &'a Scan,
    provider: Provider,
    custom: Option<custom::Identity<'a>>,
}

struct Delivered {
    queue: Queue,
    observed: Vec<Observation>,
    complete: bool,
    failure: Option<AppError>,
}

impl Delivery<'_> {
    async fn deliver(
        &self,
        mut queue: Queue,
        process: &mut Process,
        discovered: Discovery,
        summary: &mut Summary,
    ) -> Result<Delivered, AppError> {
        let width = process.read_width(self.scan.policy.parallel_reads);
        let mut complete = discovered.complete;
        let mut progress =
            progress::Sources::start(Instant::now(), discovered.sources.len() as u64);
        let mut sources = discovered.sources.into_iter();
        let mut observed = Vec::new();
        let mut configure_cache = self.custom.is_none() && process.supports_parse_cache();
        let failure = 'windows: loop {
            if sources.as_slice().is_empty() {
                break None;
            }
            let window = sources.by_ref().take(width).collect();
            let (returned, planned) = self.plan(queue, window, configure_cache).await?;
            queue = returned;
            if planned.needs_parse_cache {
                if let Err(error) = process
                    .configure_parse_cache(queue.directory.join("reader-cache"))
                    .await
                {
                    break Some(error);
                }
                configure_cache = false;
            }
            let mut reads = match process.start_reads(planned.reads).await {
                Ok(reads) => reads.into_iter(),
                Err(error) => break Some(error),
            };
            for action in planned.actions {
                match action {
                    Action::Skip => {}
                    Action::Observe(job) => {
                        summary.scanned_sources += 1;
                        summary.unchanged_sources += 1;
                        queue = self.observe(queue, job, &mut observed).await?;
                    }
                    Action::Read(job) => {
                        let pending = reads
                            .next()
                            .ok_or_else(|| AppError::internal("missing planned connector read"))?;
                        let (returned, outcome, warnings) = capture_source(
                            self.config,
                            queue,
                            self.scan,
                            process,
                            pending,
                            &job,
                            self.custom,
                        )
                        .await?;
                        queue = returned;
                        match outcome {
                            Outcome::Uploaded => summary.uploaded_sources += 1,
                            Outcome::Rejected => {
                                summary.rejected_sources += 1;
                                complete = false;
                            }
                            Outcome::ConnectorFailed(error) => break 'windows Some(error),
                        }
                        summary.scanned_sources += 1;
                        summary.malformed_records += warnings.malformed;
                        if let Some(issue) = warnings.first_record_issue {
                            summary.record_diagnostics.record(issue);
                        }
                    }
                }
                progress.advance();
            }
        };
        Ok(Delivered {
            queue,
            observed,
            complete,
            failure,
        })
    }

    async fn plan(
        &self,
        queue: Queue,
        offered: Vec<connector::Source>,
        configure_cache: bool,
    ) -> Result<(Queue, Window), AppError> {
        let scan = self.scan;
        let mut jobs = Vec::with_capacity(offered.len());
        for source in offered {
            let key = self
                .custom
                .map_or_else(|| source.key.clone(), |custom| custom.key(&source.key));
            let previous_pipe =
                self.custom
                    .filter(|custom| custom.legacy.is_some())
                    .map(|custom| Source {
                        provider: self.provider,
                        key: custom::source_key(custom.exporter, &source.key),
                    });
            jobs.push((
                Checkpoint {
                    source: Source {
                        provider: self.provider,
                        key,
                    },
                    stamp: stamp(self.provider, scan, &source)?,
                },
                source,
                previous_pipe,
            ));
        }
        let cutoff = scan.cutoff;
        let reread = scan.policy.reread;
        let recipe = scan.recipe.clone();
        let custom = self.custom.is_some();
        crate::blocking(move || {
            let mut window = Window {
                actions: Vec::with_capacity(jobs.len()),
                reads: Vec::new(),
                needs_parse_cache: false,
            };
            for (job, source, previous_pipe) in jobs {
                if let Some(previous) = previous_pipe
                    && queue.checkpoint(&previous)?.is_some()
                {
                    return Err(AppError::configuration(
                        "configure legacy inbox handover before the connector's first pipe import",
                    ));
                }
                let activity_known = source.activity_ns.is_some() || !custom;
                let action = if activity_known
                    && cutoff.is_some_and(|cutoff| job.stamp.modified_ns < cutoff)
                    && !queue.needs_reinterpretation(&job.source, &recipe)?
                {
                    Action::Skip
                } else if !reread && queue.checkpoint_matches(&job.source, &job.stamp)? {
                    Action::Observe(job)
                } else {
                    if configure_cache && !window.needs_parse_cache {
                        // Only start the cache when history is being reread.
                        // Cold backfills avoid writing a second local copy.
                        window.needs_parse_cache = queue.checkpoint(&job.source)?.is_some();
                    }
                    window.reads.push(source);
                    Action::Read(job)
                };
                window.actions.push(action);
            }
            Ok((queue, window))
        })
        .await
    }

    async fn observe(
        &self,
        mut queue: Queue,
        job: Checkpoint,
        observed: &mut Vec<Observation>,
    ) -> Result<Queue, AppError> {
        if self.scan.batched {
            observed.push(Observation {
                source: job.source,
                stamp: job.stamp,
            });
            if observed.len() == MAX_OBSERVATIONS {
                queue = observe(queue, &self.scan.id, std::mem::take(observed)).await?;
            }
            Ok(queue)
        } else {
            queue = command(
                queue,
                Command::ObserveSource {
                    scan: self.scan.id.clone(),
                    source: job.source,
                    stamp: job.stamp,
                },
            )
            .await?;
            drain(self.config, queue).await
        }
    }
}

struct Window {
    actions: Vec<Action>,
    reads: Vec<connector::Source>,
    needs_parse_cache: bool,
}

enum Action {
    Skip,
    Observe(Checkpoint),
    Read(Checkpoint),
}
