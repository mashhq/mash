//! Stage one snapshot through the connector pipe and publish it durably.
use super::delivery::Delivery;
use super::{Checkpoint, Process, Queue, Scan, capture, command, custom, drain, identity, stamp};
use crate::{AppError, ErrorKind, config::SharedConfig, connectors::ReadError};
use mash_ingest::{
    NormalizedMessage,
    connector::{self, PendingRead, ReadOutcome},
    ingestion::{self, Command, Source},
    messages::Builder,
};
use mash_model::diagnostics::RecordIssue;
use std::sync::Arc;

#[cfg(test)]
mod tests;

pub(super) enum Outcome {
    Uploaded,
    Rejected,
    ConnectorFailed(AppError),
}

#[derive(Default)]
pub(super) struct Warnings {
    pub(super) malformed: u64,
    pub(super) first_record_issue: Option<RecordIssue>,
    pub(super) inbox_problem: Option<String>,
}

pub(super) struct Reads<'a> {
    process: &'a mut Process,
    pending: std::vec::IntoIter<PendingRead>,
    staged: Option<Result<Captured, AppError>>,
}

impl<'a> Reads<'a> {
    pub(super) fn new(process: &'a mut Process, pending: Vec<PendingRead>) -> Self {
        Self {
            process,
            pending: pending.into_iter(),
            staged: None,
        }
    }

    pub(super) async fn publish(
        &mut self,
        delivery: &Delivery<'_>,
        queue: Queue,
        job: Checkpoint,
        next: Option<&Checkpoint>,
        more_windows: bool,
    ) -> Result<(Queue, Outcome, Warnings), AppError> {
        let captured = match self.staged.take() {
            Some(captured) => captured?,
            None => self.capture(delivery, job).await?,
        };
        let next = next.filter(|_| !matches!(captured.snapshot, Read::Failed(_)));
        let publish = publish_source(
            delivery.config,
            queue,
            delivery.scan,
            captured,
            next.is_some() || more_windows,
        );
        let Some(next) = next else {
            return publish.await;
        };
        let (published, staged) = tokio::try_join!(publish, async {
            // Report read errors in source order. A failed upload can stop
            // the read immediately, leaving its own durable queue intact.
            Ok(self.capture(delivery, next.clone()).await)
        })?;
        self.staged = Some(staged);
        Ok(published)
    }

    async fn capture(
        &mut self,
        delivery: &Delivery<'_>,
        job: Checkpoint,
    ) -> Result<Captured, AppError> {
        let pending = self
            .pending
            .next()
            .ok_or_else(|| AppError::internal("missing planned connector read"))?;
        capture_source(delivery.scan, self.process, pending, job, delivery.custom).await
    }
}

struct Captured {
    job: Checkpoint,
    snapshot: Read,
    warnings: Warnings,
}

#[tracing::instrument(name = "connector_capture", skip_all, fields(provider = %job.source.provider))]
async fn capture_source(
    scan: &Scan,
    process: &mut Process,
    pending: PendingRead,
    mut job: Checkpoint,
    custom: Option<custom::Identity<'_>>,
) -> Result<Captured, AppError> {
    let exporter = custom.map(|custom| custom.exporter);
    let complete = read_source(process, pending, &job.source, exporter).await;
    let (snapshot, warnings) = match complete {
        Ok(read) => {
            if let Some(custom) = custom
                && let Read::Complete(snapshot) = &read.snapshot
                && let Err(error) = custom.validate_chat(&read.source.key, &snapshot.metadata.id)
            {
                return Ok(Captured {
                    job,
                    snapshot: Read::Failed(error),
                    warnings: read.warnings,
                });
            }
            job.stamp = stamp(job.source.provider, scan, &read.source)?;
            (read.snapshot, read.warnings)
        }
        Err(ReadError::Connector(error)) if error.error.kind == ErrorKind::SourceChanged => {
            (Read::Incomplete, Warnings::default())
        }
        Err(ReadError::Connector(error)) => (Read::Failed(error), Warnings::default()),
        Err(ReadError::Staging(error)) if error.error.kind == ErrorKind::Usage => (
            Read::Failed(AppError::usage("connector sent invalid message rows")),
            Warnings::default(),
        ),
        Err(ReadError::Staging(error)) => return Err(error),
    };
    Ok(Captured {
        job,
        snapshot,
        warnings,
    })
}

#[tracing::instrument(name = "connector_publish", skip_all, fields(provider = %captured.job.source.provider))]
async fn publish_source(
    config: &SharedConfig,
    mut queue: Queue,
    scan: &Scan,
    captured: Captured,
    more_reads: bool,
) -> Result<(Queue, Outcome, Warnings), AppError> {
    let Captured {
        job,
        snapshot,
        warnings,
    } = captured;
    let outcome = match snapshot {
        Read::Complete(snapshot) => {
            let grouped = crate::shared::client::ingestion::supports_batches(config);
            let may_delta = scan.batched && !scan.policy.reread;
            let (returned, may_delta) = crate::blocking({
                let source = job.source.clone();
                move || {
                    let may_delta = may_delta && queue.base(&source).is_some();
                    Ok((queue, may_delta))
                }
            })
            .await?;
            queue = returned;
            if grouped && may_delta {
                queue = drain(config, queue).await?;
            }
            queue = enqueue(
                queue,
                scan,
                &job,
                Arc::clone(&snapshot),
                false,
                grouped && more_reads && !may_delta,
            )
            .await?;
            if grouped && more_reads && !may_delta {
                let (returned, full) = crate::blocking(move || {
                    let full = queue.pending_batch_full()?;
                    Ok((queue, full))
                })
                .await?;
                queue = returned;
                if !full {
                    return Ok((queue, Outcome::Uploaded, warnings));
                }
            }
            queue = drain(config, queue).await?;
            if queue.take_rejected_delta().is_some() {
                // Retry from the same verified snapshot. Another request on
                // the pipe could race outstanding replies in this batch.
                queue = enqueue(queue, scan, &job, snapshot, true, false).await?;
            }
            Outcome::Uploaded
        }
        Read::Empty => {
            let scan_id = scan.id.clone();
            let checkpoint = job;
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
            Outcome::Uploaded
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
            Outcome::Rejected
        }
        Read::Failed(error) => {
            return Ok((
                drain(config, queue).await?,
                Outcome::ConnectorFailed(error),
                warnings,
            ));
        }
    };
    Ok((drain(config, queue).await?, outcome, warnings))
}

#[tracing::instrument(name = "connector_enqueue", skip_all, fields(whole = whole))]
async fn enqueue(
    mut queue: Queue,
    scan: &Scan,
    job: &Checkpoint,
    snapshot: Arc<capture::Snapshot>,
    whole: bool,
    grouped: bool,
) -> Result<Queue, AppError> {
    let id = scan.id.clone();
    let policy = scan.policy.clone();
    let recipe = scan.recipe.clone();
    let stamp = job.stamp.clone();
    let deltas = scan.batched && !policy.reread && !whole;
    crate::blocking(move || {
        if grouped {
            queue.begin_seal_group()?;
        }
        let base = deltas
            .then(|| queue.base(&snapshot.source))
            .flatten()
            .filter(|base| base.compatible(snapshot.source.provider, &recipe));
        capture::enqueue_snapshot(
            &mut queue,
            id,
            identity()?,
            &snapshot,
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
    Complete(Arc<capture::Snapshot>),
    Empty,
    Incomplete,
    Failed(AppError),
}

struct VerifiedRead {
    snapshot: Read,
    warnings: Warnings,
    source: connector::Source,
}

#[tracing::instrument(name = "connector_snapshot", skip_all)]
async fn read_source(
    process: &mut Process,
    pending: PendingRead,
    source: &Source,
    exporter: Option<&str>,
) -> Result<VerifiedRead, ReadError> {
    let stage = Stage {
        builder: Builder::default(),
        custom: exporter.map(custom::Rows::new),
    };
    let (snapshot, stage) = process
        .receive_read(pending, stage, |stage, chat, rows| {
            let chat_id = stage.custom.as_ref().map(|_| chat.id.clone());
            stage.push(chat_id, rows)
        })
        .await?;
    let read = match (snapshot.outcome, snapshot.chat) {
        (ReadOutcome::Complete, Some(chat)) => {
            let exporter = exporter.map(str::to_owned);
            let custom = exporter.is_some();
            let staged = crate::blocking(move || {
                let messages = stage.builder.finish()?;
                let chat = if let Some(exporter) = exporter {
                    custom::metadata(&exporter, *chat, &messages)?
                } else {
                    *chat
                };
                Ok((chat, messages))
            })
            .await;
            let (chat, messages) = match staged {
                Err(error) if custom && error.error.kind == ErrorKind::Usage => {
                    return Ok(VerifiedRead {
                        snapshot: Read::Incomplete,
                        warnings: Warnings {
                            malformed: 1,
                            first_record_issue: None,
                            inbox_problem: None,
                        },
                        source: snapshot.source,
                    });
                }
                result => result.map_err(ReadError::Staging)?,
            };
            let enrichment = chat.enrichment.ok_or_else(|| {
                ReadError::Connector(AppError::usage("reader did not supply chat provenance"))
            })?;
            Read::Complete(Arc::new(capture::Snapshot {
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
        _ => {
            return Err(ReadError::Connector(AppError::usage(
                "connector returned an invalid snapshot",
            )));
        }
    };
    Ok(VerifiedRead {
        snapshot: read,
        warnings: Warnings {
            malformed: snapshot.malformed_records,
            first_record_issue: snapshot
                .first_record_issue
                .filter(|issue| exporter.is_none() && issue.provider == source.provider),
            inbox_problem: snapshot.inbox_problem,
        },
        source: snapshot.source,
    })
}

struct Stage {
    builder: Builder,
    custom: Option<custom::Rows>,
}

impl Stage {
    async fn push(
        mut self,
        chat_id: Option<String>,
        rows: Vec<NormalizedMessage>,
    ) -> Result<Self, AppError> {
        crate::blocking(move || {
            for mut row in rows {
                if let Some((custom, chat)) = self.custom.as_mut().zip(chat_id.as_deref()) {
                    custom.prepare(chat, &mut row)?;
                }
                let position = self.builder.push(row)? as u64;
                if position >= ingestion::MAX_SOURCE_MESSAGES {
                    return Err(AppError::usage(
                        "connector source exceeds its message limit",
                    ));
                }
                if self.builder.storage_bytes() > ingestion::MAX_SOURCE_BYTES {
                    return Err(AppError::usage("connector source exceeds its byte limit"));
                }
            }
            Ok(self)
        })
        .await
    }
}
