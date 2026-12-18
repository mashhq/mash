//! Index history emitted by a shipped connector without reading its source in Mash.

use super::{Checkpoint, Queue, Scan, Summary, capture, command, identity, observe, progress};
use crate::{
    AppError, ErrorKind,
    config::SharedConfig,
    connectors::{Process, manifest::Connector},
    provider::Provider,
    shared::client::ingestion::drain,
};
use mash_ingest::{
    NormalizedMessage,
    connector::{self, ReadOutcome},
    discovery::Reach,
    ingestion::{self, Command, MAX_OBSERVATIONS, Observation, Source, Stamp},
    messages::Builder,
};
use std::{collections::BTreeSet, path::PathBuf, time::Instant};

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
    let sessions = match reach {
        Reach::Sessions(sessions) => Some(sessions.clone()),
        Reach::Everything | Reach::Recent => None,
    };
    let mut discovered = process.scan(sessions.clone()).await?;
    discovered
        .sources
        .sort_by_key(|source| std::cmp::Reverse(source.activity_ns));
    let initial_keys = keys(&discovered.sources);
    let mut complete = discovered.complete;
    let mut progress = progress::Sources::start(Instant::now(), discovered.sources.len() as u64);
    let scan_id = scan.id.clone();
    queue = command(
        queue,
        Command::StartScan {
            scan: scan_id.clone(),
            provider,
            authoritative,
            cutoff_modified_ns: scan.cutoff,
            selection: reach.selection(),
            interpretation_version: mash_ingest::certificate::interpretation_version(provider),
        },
    )
    .await?;
    queue = drain(config, queue).await?;
    let mut observed = Vec::new();
    for offered in discovered.sources {
        let (source, stamp) = stamp(provider, &scan, &offered)?;
        let job = Checkpoint { source, stamp };
        let (returned, decision) = decision(queue, &scan, &job).await?;
        queue = returned;
        match decision {
            Decision::Skip => {}
            Decision::Unchanged => {
                summary.scanned_sources += 1;
                summary.unchanged_sources += 1;
                if scan.batched {
                    observed.push(Observation {
                        source: job.source,
                        stamp: job.stamp,
                    });
                    if observed.len() == MAX_OBSERVATIONS {
                        queue = observe(queue, &scan_id, std::mem::take(&mut observed)).await?;
                    }
                } else {
                    queue = command(
                        queue,
                        Command::ObserveSource {
                            scan: scan_id.clone(),
                            source: job.source,
                            stamp: job.stamp,
                        },
                    )
                    .await?;
                    queue = drain(config, queue).await?;
                }
            }
            Decision::Read => {
                summary.scanned_sources += 1;
                match capture_source(config, queue, &scan, &mut process, offered, &job).await? {
                    (returned, Outcome::Uploaded { malformed }) => {
                        queue = returned;
                        summary.uploaded_sources += 1;
                        summary.malformed_records += malformed;
                    }
                    (returned, Outcome::Rejected { malformed }) => {
                        queue = returned;
                        summary.rejected_sources += 1;
                        summary.malformed_records += malformed;
                        complete = false;
                    }
                }
            }
        }
        progress.advance();
    }
    if authoritative && complete {
        let final_state = process.scan(sessions).await?;
        complete = final_state.complete && keys(&final_state.sources) == initial_keys;
    }
    process.stop().await?;
    summary.incomplete_scans += u64::from(!complete);
    finish(config, queue, scan_id, observed, complete).await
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
    scan: &Scan,
    source: &connector::Source,
) -> Result<(Source, Stamp), AppError> {
    if source.key.len() != 64 || !source.key.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return Err(AppError::usage(
            "connector returned an invalid source identity",
        ));
    }
    Ok((
        Source {
            provider,
            key: source.key.clone(),
        },
        Stamp {
            size_bytes: u64::try_from(source.size_bytes.unwrap_or_default())
                .map_err(|_| AppError::usage("connector returned a negative source size"))?,
            modified_ns: source.activity_ns.unwrap_or_default(),
            fingerprint: format!("{}{}", scan.recipe, source.revision),
            interpretation_version: mash_ingest::certificate::interpretation_version(provider),
        },
    ))
}

enum Decision {
    Skip,
    Unchanged,
    Read,
}

async fn decision(
    queue: Queue,
    scan: &Scan,
    job: &Checkpoint,
) -> Result<(Queue, Decision), AppError> {
    let job = job.clone();
    let cutoff = scan.cutoff;
    let reread = scan.policy.reread;
    let recipe = scan.recipe.clone();
    crate::blocking(move || {
        let decision = if cutoff.is_some_and(|cutoff| job.stamp.modified_ns < cutoff)
            && !queue.needs_reinterpretation(&job.source, &recipe)?
        {
            Decision::Skip
        } else if !reread && queue.checkpoint_matches(&job.source, &job.stamp)? {
            Decision::Unchanged
        } else {
            Decision::Read
        };
        Ok((queue, decision))
    })
    .await
}

enum Outcome {
    Uploaded { malformed: u64 },
    Rejected { malformed: u64 },
}

async fn capture_source(
    config: &SharedConfig,
    mut queue: Queue,
    scan: &Scan,
    process: &mut Process,
    offered: connector::Source,
    job: &Checkpoint,
) -> Result<(Queue, Outcome), AppError> {
    let complete = read_source(process, offered.clone(), &job.source).await;
    let (snapshot, malformed) = match complete {
        Ok(value) => value,
        Err(error) if error.error.kind == ErrorKind::SourceChanged => (Read::Incomplete, 0),
        Err(error) => return Err(error),
    };
    let outcome = match snapshot {
        Read::Complete(snapshot) => {
            queue = enqueue(queue, scan, job, *snapshot, false).await?;
            queue = drain(config, queue).await?;
            if queue.take_rejected_delta().is_some() {
                let (read, _) = read_source(process, offered, &job.source).await?;
                let Read::Complete(snapshot) = read else {
                    return Err(AppError::source_changed());
                };
                queue = enqueue(queue, scan, job, *snapshot, true).await?;
            }
            Outcome::Uploaded { malformed }
        }
        Read::Empty => {
            let scan_id = scan.id.clone();
            let checkpoint = job.clone();
            queue = crate::blocking(move || {
                queue.enqueue(
                    [Ok(Command::RemoveSource {
                        scan: scan_id,
                        source: checkpoint.source.clone(),
                        stamp: checkpoint.stamp.clone(),
                    })],
                    Some(&checkpoint),
                )?;
                Ok(queue)
            })
            .await?;
            Outcome::Uploaded { malformed }
        }
        Read::Incomplete => {
            queue = command(
                queue,
                Command::RejectSource {
                    scan: scan.id.clone(),
                    source: job.source.clone(),
                    stamp: job.stamp.clone(),
                },
            )
            .await?;
            Outcome::Rejected { malformed }
        }
    };
    Ok((drain(config, queue).await?, outcome))
}

async fn enqueue(
    mut queue: Queue,
    scan: &Scan,
    job: &Checkpoint,
    snapshot: capture::Snapshot,
    whole: bool,
) -> Result<Queue, AppError> {
    let id = scan.id.clone();
    let policy = scan.policy.clone();
    let recipe = scan.recipe.clone();
    let stamp = job.stamp.clone();
    let deltas = scan.batched && !policy.reread && !whole;
    crate::blocking(move || {
        let base = deltas
            .then(|| queue.base(&snapshot.source))
            .flatten()
            .filter(|base| base.compatible(snapshot.source.provider, &recipe));
        capture::enqueue_snapshot(
            &mut queue,
            id,
            identity()?,
            snapshot,
            stamp,
            capture::Reading {
                attachments: policy.attachments,
                policy: policy.redaction,
                recipe,
                base,
            },
        )?;
        Ok(queue)
    })
    .await
}

enum Read {
    Complete(Box<capture::Snapshot>),
    Empty,
    Incomplete,
}

async fn read_source(
    process: &mut Process,
    offered: connector::Source,
    source: &Source,
) -> Result<(Read, u64), AppError> {
    let mut staged = Some((Builder::default(), 0_u64));
    let snapshot = process
        .read(offered, async |rows: Vec<NormalizedMessage>| {
            let (mut builder, mut bytes) = staged
                .take()
                .ok_or_else(|| AppError::internal("connector staging stopped"))?;
            staged = Some(
                crate::blocking(move || {
                    for row in rows {
                        bytes = bytes.saturating_add(builder.push(row)? as u64);
                        if bytes > ingestion::MAX_SOURCE_BYTES {
                            return Err(AppError::usage("connector source exceeds its byte limit"));
                        }
                    }
                    Ok((builder, bytes))
                })
                .await?,
            );
            Ok(())
        })
        .await?;
    let read = match (snapshot.outcome, snapshot.chat) {
        (ReadOutcome::Complete, Some(chat)) => {
            let (builder, _) = staged
                .take()
                .ok_or_else(|| AppError::internal("connector staging stopped"))?;
            let messages = crate::blocking(move || builder.finish()).await?;
            let enrichment = chat
                .enrichment
                .ok_or_else(|| AppError::usage("reader did not supply chat provenance"))?;
            Read::Complete(Box::new(capture::Snapshot {
                source: source.clone(),
                metadata: ingestion::Chat {
                    id: chat.id,
                    source_session: chat.source_session,
                    title: chat.title,
                    project: chat.project,
                    main_project: chat.main_project,
                    repository: chat.repository,
                    created_at: chat.created_at,
                    updated_at: chat.updated_at,
                    subagent: chat.subagent,
                    delivery: chat.origin,
                    ssh_copy: chat.ssh_copy,
                    enrichment,
                    started: chat.started,
                },
                lineage: chat.lineage,
                messages,
            }))
        }
        (ReadOutcome::Empty, None) => Read::Empty,
        (ReadOutcome::Incomplete, None) => Read::Incomplete,
        _ => return Err(AppError::usage("connector returned an invalid snapshot")),
    };
    Ok((read, snapshot.malformed_records))
}
