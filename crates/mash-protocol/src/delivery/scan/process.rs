//! Index history emitted by a shipped connector without reading its source in Mash.

use super::{Checkpoint, Queue, Scan, Summary, capture, command, identity, observe, progress};
use crate::{
    AppError,
    config::SharedConfig,
    connectors::{Process, manifest::Connector},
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
    pub scan: Scan,
}

pub(super) async fn run(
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
        scan,
    } = pass;
    let mut process = connector.start(roots, authoritative).await?;
    let exporter = (provider == Provider::Custom).then_some(connector.id.as_str());
    let sessions = match reach {
        Reach::Sessions(sessions) => Some(sessions.clone()),
        Reach::Everything | Reach::Recent => None,
    };
    let mut discovered = process.scan(sessions.clone()).await?;
    if sessions.is_some() && discovered.sources.is_empty() {
        process.stop().await?;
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
    let (returned, observed, mut complete) = Delivery {
        config,
        scan: &scan,
        provider,
        exporter,
    }
    .deliver(queue, &mut process, discovered, summary)
    .await?;
    queue = returned;
    if authoritative && complete {
        let final_state = process.scan(sessions).await?;
        complete = final_state.complete && keys(&final_state.sources) == initial_keys;
    }
    process.stop().await?;
    summary.incomplete_scans += u64::from(!complete);
    finish(config, queue, scan.id, observed, complete).await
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

fn stamp(
    provider: Provider,
    exporter: Option<&str>,
    scan: &Scan,
    source: &connector::Source,
) -> Result<(Source, Stamp), AppError> {
    let key = if let Some(exporter) = exporter {
        if source.revision.is_empty() {
            return Err(AppError::usage(
                "custom connector returned an empty source revision",
            ));
        }
        custom::source_key(exporter, &source.key)
    } else if source.key.len() == 64 && source.key.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        source.key.clone()
    } else {
        return Err(AppError::usage(
            "connector returned an invalid source identity",
        ));
    };
    Ok((
        Source { provider, key },
        Stamp {
            size_bytes: u64::try_from(source.size_bytes.unwrap_or_default())
                .map_err(|_| AppError::usage("connector returned a negative source size"))?,
            modified_ns: source.activity_ns.unwrap_or_default(),
            fingerprint: format!("{}{}", scan.recipe, source.revision),
            interpretation_version: mash_ingest::certificate::interpretation_version(provider),
        },
    ))
}

struct Delivery<'a> {
    config: &'a SharedConfig,
    scan: &'a Scan,
    provider: Provider,
    exporter: Option<&'a str>,
}

impl Delivery<'_> {
    async fn deliver(
        &self,
        mut queue: Queue,
        process: &mut Process,
        discovered: crate::connectors::Discovery,
        summary: &mut Summary,
    ) -> Result<(Queue, Vec<Observation>, bool), AppError> {
        let width = process.read_width(self.scan.policy.parallel_reads);
        let mut complete = discovered.complete;
        let mut progress =
            progress::Sources::start(Instant::now(), discovered.sources.len() as u64);
        let mut sources = discovered.sources.into_iter();
        let mut observed = Vec::new();
        let mut configure_cache = self.exporter.is_none() && process.supports_parse_cache();
        while !sources.as_slice().is_empty() {
            let window = sources.by_ref().take(width).collect();
            let (returned, planned) = self.plan(queue, window, configure_cache).await?;
            queue = returned;
            if planned.needs_parse_cache {
                process
                    .configure_parse_cache(queue.directory.join("reader-cache"))
                    .await?;
                configure_cache = false;
            }
            let mut reads = process.start_reads(planned.reads).await?.into_iter();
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
                            self.exporter,
                        )
                        .await?;
                        queue = returned;
                        summary.scanned_sources += 1;
                        summary.malformed_records += warnings.malformed;
                        if let Some(issue) = warnings.first_record_issue {
                            summary.record_diagnostics.record(issue);
                        }
                        match outcome {
                            Outcome::Uploaded => summary.uploaded_sources += 1,
                            Outcome::Rejected => {
                                summary.rejected_sources += 1;
                                complete = false;
                            }
                        }
                    }
                }
                progress.advance();
            }
        }
        Ok((queue, observed, complete))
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
            let (identity, stamp) = stamp(self.provider, self.exporter, scan, &source)?;
            jobs.push((
                Checkpoint {
                    source: identity,
                    stamp,
                },
                source,
            ));
        }
        let cutoff = scan.cutoff;
        let reread = scan.policy.reread;
        let recipe = scan.recipe.clone();
        let custom = self.exporter.is_some();
        crate::blocking(move || {
            let mut window = Window {
                actions: Vec::with_capacity(jobs.len()),
                reads: Vec::new(),
                needs_parse_cache: false,
            };
            for (job, source) in jobs {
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
