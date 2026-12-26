//! Plan connector reads and deliver them in scan order.
use super::super::{super::inbox::Reports, progress};
use super::read::{Outcome, Reads};
use super::{Checkpoint, Process, Queue, Scan, Summary, command, custom, drain, observe};
use crate::{AppError, config::SharedConfig, connectors::Discovery, provider::Provider};
use mash_ingest::{
    connector,
    ingestion::{Command, MAX_OBSERVATIONS, Observation, Source, Stamp},
};
use std::time::Instant;

pub(super) fn stamp(
    provider: Provider,
    scan: &Scan,
    source: &connector::Source,
) -> Result<Stamp, AppError> {
    Ok(Stamp {
        size_bytes: u64::try_from(source.size_bytes.unwrap_or_default())
            .map_err(|_| AppError::usage("connector returned a negative source size"))?,
        modified_ns: source.activity_ns.unwrap_or_default(),
        fingerprint: format!("{}{}", scan.recipe, source.revision),
        interpretation_version: mash_ingest::certificate::interpretation_version(provider),
    })
}

pub(super) struct Delivery<'a> {
    pub(super) config: &'a SharedConfig,
    pub(super) scan: &'a Scan,
    pub(super) provider: Provider,
    pub(super) custom: Option<custom::Identity<'a>>,
}

pub(super) struct Delivered {
    pub(super) queue: Queue,
    pub(super) observed: Vec<Observation>,
    pub(super) complete: bool,
    pub(super) failure: Option<AppError>,
    pub(super) inbox_reports: Reports,
}

impl Delivery<'_> {
    pub(super) async fn deliver(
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
        let mut inbox_files = discovered.inbox_files;
        let mut inbox_reports = Reports::default();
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
            let pending = match process.start_reads(planned.reads).await {
                Ok(reads) => reads,
                Err(error) => break Some(error),
            };
            let mut reads = Reads::new(process, pending);
            let mut actions = planned.actions.into_iter().peekable();
            while let Some(action) = actions.next() {
                match action {
                    Action::Skip(job) => {
                        if let Some(file) = inbox_files.remove(&job.source.key) {
                            inbox_reports.observe_file(&file.exporter, &file.name, None);
                        }
                    }
                    Action::Observe(job) => {
                        summary.scanned_sources += 1;
                        summary.unchanged_sources += 1;
                        if let Some(file) = inbox_files.remove(&job.source.key) {
                            inbox_reports.observe_file(&file.exporter, &file.name, None);
                        }
                        queue = self.observe(queue, job, &mut observed).await?;
                    }
                    Action::Read(job) => {
                        let source_key = job.source.key.clone();
                        let (next, across_windows) = match actions.peek() {
                            Some(Action::Read(next)) => (Some(next), false),
                            Some(_) => (None, false),
                            None => (None, !sources.as_slice().is_empty()),
                        };
                        let (returned, outcome, warnings) = reads
                            .publish(self, queue, job, next, across_windows)
                            .await?;
                        queue = returned;
                        let rejected = match outcome {
                            Outcome::Uploaded => {
                                summary.uploaded_sources += 1;
                                false
                            }
                            Outcome::Rejected => {
                                summary.rejected_sources += 1;
                                complete = false;
                                true
                            }
                            Outcome::ConnectorFailed(error) => break 'windows Some(error),
                        };
                        if let Some(file) = inbox_files.remove(&source_key) {
                            let problem = rejected.then(|| {
                                warnings.inbox_problem.unwrap_or_else(|| {
                                    "inbox source changed while it was read".to_owned()
                                })
                            });
                            inbox_reports.observe_file(&file.exporter, &file.name, problem);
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
        queue = drain(self.config, queue).await?;
        Ok(Delivered {
            queue,
            observed,
            complete,
            failure,
            inbox_reports,
        })
    }

    #[tracing::instrument(name = "connector_read_plan", skip_all, fields(sources = offered.len()))]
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
                    Action::Skip(job)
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
    Skip(Checkpoint),
    Observe(Checkpoint),
    Read(Checkpoint),
}
