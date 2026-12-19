//! Read historical exports from the legacy inbox.
use super::source::{self, Outcome, Parsed, Planned, Scan, SourceState};
use super::{Queue, Summary, command, observe, order, process, progress};
use crate::{AppError, config::SharedConfig, provider::Provider, shared::client::ingestion::drain};
use mash_ingest::{
    HistorySource, discovery,
    ingestion::{Command, MAX_OBSERVATIONS, Observation},
};
use std::{
    collections::{BTreeSet, VecDeque},
    sync::Arc,
};

/// One source being parsed on a blocking worker, in scan order.
type Parsing = tokio::task::JoinHandle<(HistorySource, Result<Parsed, AppError>)>;

pub(super) async fn run(
    config: &SharedConfig,
    mut queue: Queue,
    pass: process::PassConfig<'_>,
    retired_inboxes: &BTreeSet<String>,
    summary: &mut Summary,
) -> Result<Queue, AppError> {
    let process::PassConfig {
        roots,
        authoritative,
        reach,
        provider,
        scan,
        ..
    } = pass;
    let scan_id = scan.id.clone();
    let cutoff = scan.cutoff;
    let scan_roots = roots.clone();
    let reach = reach.clone();
    let selection = reach.selection();
    let prune = !matches!(reach, discovery::Reach::Sessions(_));
    let retired_inboxes = retired_inboxes.clone();
    let discovered = crate::blocking(move || {
        let mut discovered =
            legacy_discover(provider, &scan_roots, authoritative, &retired_inboxes)?;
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
        inbox_reports: super::super::inbox::Reports::default(),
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
            Ok(legacy_discover(provider, &roots, true, &BTreeSet::new())
                .is_ok_and(|found| discovery::source_layout(&found.sources) == layout))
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

fn legacy_discover(
    provider: Provider,
    roots: &[std::path::PathBuf],
    authoritative: bool,
    retired_inboxes: &BTreeSet<String>,
) -> Result<discovery::Discovery, AppError> {
    if provider == Provider::Custom {
        return mash_ingest::inbox::discover_except(roots, authoritative, retired_inboxes);
    }
    #[cfg(test)]
    return discovery::discover_history_files(provider, roots, authoritative);
    #[cfg(not(test))]
    Err(AppError::internal(
        "legacy discovery is only available for the custom inbox",
    ))
}

/// One agent's scan as it reads its sources.
struct Pass {
    provider: crate::provider::Provider,
    scan: Arc<Scan>,
    complete: bool,
    /// Unchanged sources for the next observation batch: each one alone
    /// costs a durable job here and a transaction there.
    observed: Vec<Observation>,
    inbox_reports: super::super::inbox::Reports,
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
