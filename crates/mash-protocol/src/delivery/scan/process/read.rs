//! Stage one snapshot through the connector pipe and publish it durably.
use super::{Checkpoint, Process, Queue, Scan, capture, command, custom, drain, identity};
use crate::{AppError, ErrorKind, config::SharedConfig};
use mash_ingest::{
    NormalizedMessage,
    connector::{self, ReadOutcome},
    ingestion::{self, Command, Source},
    messages::Builder,
};
use mash_model::diagnostics::RecordIssue;

pub(super) enum Outcome {
    Uploaded,
    Rejected,
}

#[derive(Default)]
pub(super) struct Warnings {
    pub(super) malformed: u64,
    pub(super) first_record_issue: Option<RecordIssue>,
}

pub(super) async fn capture_source(
    config: &SharedConfig,
    mut queue: Queue,
    scan: &Scan,
    process: &mut Process,
    offered: connector::Source,
    job: &Checkpoint,
    exporter: Option<&str>,
) -> Result<(Queue, Outcome, Warnings), AppError> {
    let complete = read_source(process, offered.clone(), &job.source, exporter).await;
    let (snapshot, warnings) = match complete {
        Ok(value) => value,
        Err(error) if error.error.kind == ErrorKind::SourceChanged => {
            (Read::Incomplete, Warnings::default())
        }
        Err(error) => return Err(error),
    };
    let outcome = match snapshot {
        Read::Complete(snapshot) => {
            queue = enqueue(queue, scan, job, *snapshot, false).await?;
            queue = drain(config, queue).await?;
            if queue.take_rejected_delta().is_some() {
                let (read, _) = read_source(process, offered, &job.source, exporter).await?;
                let Read::Complete(snapshot) = read else {
                    return Err(AppError::source_changed());
                };
                queue = enqueue(queue, scan, job, *snapshot, true).await?;
            }
            Outcome::Uploaded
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
    };
    Ok((drain(config, queue).await?, outcome, warnings))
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
    exporter: Option<&str>,
) -> Result<(Read, Warnings), AppError> {
    let stage = Stage {
        builder: Builder::default(),
        bytes: 0,
        custom: exporter.map(custom::Rows::new),
    };
    let (snapshot, stage) = process
        .read(offered, stage, |stage, chat, rows| {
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
                    return Ok((
                        Read::Incomplete,
                        Warnings {
                            malformed: 1,
                            first_record_issue: None,
                        },
                    ));
                }
                result => result?,
            };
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
    Ok((
        read,
        Warnings {
            malformed: snapshot.malformed_records,
            first_record_issue: snapshot
                .first_record_issue
                .filter(|issue| exporter.is_none() && issue.provider == source.provider),
        },
    ))
}

struct Stage {
    builder: Builder,
    bytes: u64,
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
                self.bytes = self.bytes.saturating_add(self.builder.push(row)? as u64);
                if self.bytes > ingestion::MAX_SOURCE_BYTES {
                    return Err(AppError::usage("connector source exceeds its byte limit"));
                }
            }
            Ok(self)
        })
        .await
    }
}
