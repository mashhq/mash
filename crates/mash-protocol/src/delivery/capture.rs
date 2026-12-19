//! Bounded canonical upload capture from the six concrete native history adapters.
use super::{
    Checkpoint, Queue, Sealed,
    base::{self, SourceBase, Tail},
};
use crate::{AppError, attachments, redaction};
use mash_ingest::{
    Chat, NormalizedMessage,
    ingestion::{self, Command, Source, Stamp, chain::Chain},
};
use std::collections::VecDeque;

const CHUNK_BYTES: usize = 16 * 1024 * 1024;

/// How a source is read and what this computer kept of it.
pub struct Reading {
    pub attachments: attachments::Configuration,
    pub policy: redaction::Policy,
    /// The ingestion recipe the source's stamp fingerprint begins with.
    pub recipe: String,
    /// The source's acknowledged base, when a delta may continue it.
    pub base: Option<SourceBase>,
}

pub(super) struct Snapshot {
    pub source: Source,
    pub metadata: ingestion::Chat,
    pub lineage: mash_ingest::claude::Lineage,
    pub messages: mash_ingest::messages::Messages,
}

pub fn enqueue(
    queue: &mut Queue,
    scan: String,
    attempt: String,
    chat: Chat,
    stamp: Stamp,
    reading: Reading,
) -> Result<(), AppError> {
    let snapshot = Snapshot {
        source: Source::from_native(chat.provider, &chat.source),
        metadata: ingestion::Chat::from_parsed(&chat)?,
        lineage: chat.claude_lineage.unwrap_or_default(),
        messages: chat.messages,
    };
    enqueue_snapshot(queue, scan, attempt, &snapshot, stamp, reading)
}

pub(super) fn enqueue_snapshot(
    queue: &mut Queue,
    scan: String,
    attempt: String,
    snapshot: &Snapshot,
    stamp: Stamp,
    reading: Reading,
) -> Result<(), AppError> {
    let Snapshot {
        source,
        metadata,
        lineage,
        messages,
    } = snapshot;
    let mut metadata = metadata.clone();
    mask_metadata(&mut metadata, reading.policy);
    let eligible = base::eligible(source.provider);
    // Read the prepared source once to find how much of the acknowledged
    // base it still begins with; only what follows is sent.
    let (start, tail) = match reading.base.as_ref().filter(|_| eligible) {
        Some(acknowledged) => {
            let chain = chain(queue, source, messages, &attempt, &reading)?;
            match acknowledged.continues(&chain) {
                Some((messages, value)) => {
                    let position = usize::try_from(messages)
                        .map_err(|_| AppError::internal("source base is out of range"))?;
                    (
                        Some(ingestion::Base {
                            messages,
                            chain: value.hex(),
                            lineage: None,
                        }),
                        Tail::new(messages, &chain[..position]),
                    )
                }
                None => (None, Tail::new(0, &[])),
            }
        }
        None => (None, Tail::new(0, &[])),
    };
    // With a delta, a Claude lineage that only grew is sent as what changed.
    let mut start = start;
    let sent = match (
        start.as_mut(),
        reading.base.as_ref().and_then(|base| base.lineage.as_ref()),
    ) {
        (Some(start), Some(acknowledged)) if !lineage.is_empty() => {
            match base::lineage_delta(acknowledged, lineage) {
                Some((changed, digest)) => {
                    start.lineage = Some(digest);
                    changed
                }
                None => lineage.clone(),
            }
        }
        _ => lineage.clone(),
    };
    let kept = (eligible && !lineage.is_empty()).then(|| lineage.clone());
    let skip = usize::try_from(tail.messages)
        .map_err(|_| AppError::internal("source base is out of range"))?;
    let delta = start.is_some();
    let header = Command::BeginSource {
        scan,
        attempt: attempt.clone(),
        source: source.clone(),
        stamp: stamp.clone(),
        chat: Box::new(metadata),
        base: start,
    };
    let mut capture = Capture {
        header: Some(header),
        attempt,
        lineage: sent.into_iter(),
        rows: messages.rows()?,
        skip,
        attachments: reading.attachments,
        policy: reading.policy,
        pending: VecDeque::new(),
        next_message: None,
        offset: 0,
        finished: false,
        bytes: 0,
        tail: eligible.then_some(tail),
    };
    let recipe = reading.recipe;
    let provider = source.provider;
    queue.seal(
        &mut capture,
        Some(&Checkpoint {
            source: source.clone(),
            stamp,
        }),
        |capture| Sealed {
            base: capture
                .tail
                .as_ref()
                .filter(|_| capture.finished)
                .and_then(|tail| tail.base(provider, &recipe, kept)),
            delta,
        },
    )
}

fn mask_metadata(chat: &mut ingestion::Chat, policy: redaction::Policy) {
    if let Some(delivery) = &mut chat.delivery {
        delivery.map_strings(|text| policy.text(&redaction::private(text)));
    }
    for text in [&mut chat.title, &mut chat.project, &mut chat.repository]
        .into_iter()
        .chain(
            chat.subagent
                .iter_mut()
                .flat_map(|subagent| [&mut subagent.label, &mut subagent.role]),
        )
        .flatten()
    {
        *text = policy.text(&redaction::private(text));
    }
}

/// The chain value after each message of the source as it would be sent.
/// A message as last sent is reused from `prepared` when it was read the
/// same; the digests of this read are kept for the next.
fn chain(
    queue: &Queue,
    source: &Source,
    messages: &mash_ingest::messages::Messages,
    attempt: &str,
    reading: &Reading,
) -> Result<Vec<Chain>, AppError> {
    let prepared = queue.prepared(source, &reading.recipe);
    let mut chain = Vec::with_capacity(messages.len());
    let mut digests = Vec::with_capacity(messages.len());
    let mut last = Chain::start();
    for (position, message) in messages.rows()?.enumerate() {
        let mut message = message?.into_owned();
        let read = super::reading::read_digest(&message)?;
        let sent = if let Some(sent) = prepared.sent(position, &message) {
            sent
        } else {
            prepare(&mut message, attempt, &reading.attachments, reading.policy)?;
            Chain::message_digest(&message)?
        };
        last = last.next(&sent)?;
        chain.push(last);
        digests.push((read, sent));
    }
    queue.keep_prepared(source, &reading.recipe, digests)?;
    Ok(chain)
}

struct Capture<'a> {
    header: Option<Command>,
    attempt: String,
    lineage: std::collections::btree_map::IntoIter<String, Option<String>>,
    rows: mash_ingest::messages::Rows<'a>,
    /// Leading messages the service already holds.
    skip: usize,
    attachments: attachments::Configuration,
    policy: redaction::Policy,
    pending: VecDeque<Command>,
    next_message: Option<PreparedMessage>,
    offset: u64,
    finished: bool,
    bytes: u64,
    /// The chain values of what is sent, for the next base.
    tail: Option<Tail>,
}

struct PreparedMessage {
    message: NormalizedMessage,
    attachments: Vec<Command>,
    bytes: usize,
}

impl Capture<'_> {
    fn next_command(&mut self) -> Result<Option<Command>, AppError> {
        if let Some(command) = self.pending.pop_front().or_else(|| self.header.take()) {
            return Ok(Some(command));
        }
        if self.finished {
            return Ok(None);
        }
        let parents = self
            .lineage
            .by_ref()
            .take(ingestion::MAX_CHUNK_LINEAGE)
            .collect::<mash_ingest::claude::Lineage>();
        if !parents.is_empty() {
            return Ok(Some(Command::AppendLineage {
                attempt: self.attempt.clone(),
                parents,
            }));
        }
        for _ in 0..std::mem::take(&mut self.skip) {
            self.rows.next().transpose()?;
        }
        let mut messages = Vec::new();
        let mut bytes = 0;
        while messages.len() < ingestion::MAX_CHUNK_MESSAGES && bytes < CHUNK_BYTES {
            let prepared = match self.next_message.take() {
                Some(prepared) => prepared,
                None => {
                    let Some(message) = self.rows.next() else {
                        break;
                    };
                    let mut message = message?.into_owned();
                    let attachments =
                        prepare(&mut message, &self.attempt, &self.attachments, self.policy)?;
                    let bytes = serde_json::to_vec(&message)
                        .map_err(|_| AppError::internal("could not measure captured message"))?
                        .len()
                        + 1;
                    PreparedMessage {
                        message,
                        attachments,
                        bytes,
                    }
                }
            };
            if !messages.is_empty() && bytes + prepared.bytes > CHUNK_BYTES {
                self.next_message = Some(prepared);
                break;
            }
            if let Some(tail) = &mut self.tail {
                tail.push(&prepared.message)?;
            }
            bytes += prepared.bytes;
            messages.push(prepared.message);
            self.pending.extend(prepared.attachments);
            if !self.pending.is_empty() {
                break;
            }
        }
        if messages.is_empty() {
            self.finished = true;
            return Ok(Some(Command::CommitSource {
                attempt: self.attempt.clone(),
                messages: self.offset,
            }));
        }
        let offset = self.offset;
        self.offset = self.offset.saturating_add(messages.len() as u64);
        if self.offset > ingestion::MAX_SOURCE_MESSAGES {
            return Err(AppError::usage("captured source exceeds its message limit"));
        }
        self.pending.push_back(Command::AppendMessages {
            attempt: self.attempt.clone(),
            offset,
            messages,
        });
        Ok(self.pending.pop_front())
    }
}

/// Mask a message as it is sent and retain its attachments; returns the
/// commands that upload them.
fn prepare(
    message: &mut NormalizedMessage,
    attempt: &str,
    configuration: &attachments::Configuration,
    policy: redaction::Policy,
) -> Result<Vec<Command>, AppError> {
    if let Some(source) = &mut message.source {
        source.map_strings(|text| policy.text(&redaction::private(text)));
    }
    message.content = policy.text(&redaction::private(&message.content));
    if let Some(text) = &mut message.dialogue_text {
        *text = policy.text(&redaction::private(text));
    }
    message
        .tools
        .map_strings(|text| policy.text(&redaction::private(text)));
    let mut commands = Vec::new();
    if message.attachments.is_empty() {
        return Ok(commands);
    }
    let mut builder = tempfile::Builder::new();
    builder.prefix("mash-upload-attachments-");
    mash_model::platform::private_tempdir(&mut builder);
    let scratch = builder.tempdir().map_err(AppError::io)?;
    let mut metadata = attachments::retain(
        scratch.path(),
        configuration,
        &message.id,
        &message.attachments,
    )?;
    policy.attachments(&mut metadata);
    for item in &mut metadata {
        if item.availability == attachments::Availability::Retained {
            if configuration.share_files {
                let data = attachments::read(scratch.path(), item)?;
                commands.push(Command::AppendAttachment {
                    attempt: attempt.to_owned(),
                    metadata: item.clone(),
                    data,
                });
            } else {
                item.availability = attachments::Availability::NotUploaded;
                item.bytes = None;
                item.digest = None;
            }
        }
    }
    message.attachments = metadata
        .into_iter()
        .map(|metadata| attachments::Source::Retained { metadata })
        .collect();
    Ok(commands)
}

impl Iterator for Capture<'_> {
    type Item = Result<Command, AppError>;
    fn next(&mut self) -> Option<Self::Item> {
        let command = self.next_command();
        match command {
            Ok(None) => None,
            Ok(Some(command)) => {
                let result = serde_json::to_vec(&command)
                    .map_err(|_| AppError::internal("could not measure captured source"));
                match result {
                    Ok(bytes) => {
                        self.bytes = self.bytes.saturating_add(bytes.len() as u64);
                        if self.bytes > ingestion::MAX_SOURCE_BYTES {
                            self.finished = true;
                            Some(Err(AppError::usage(
                                "captured source exceeds its byte limit",
                            )))
                        } else {
                            Some(Ok(command))
                        }
                    }
                    Err(error) => {
                        self.finished = true;
                        Some(Err(error))
                    }
                }
            }
            Err(error) => {
                self.finished = true;
                Some(Err(error))
            }
        }
    }
}

#[cfg(test)]
mod tests;
