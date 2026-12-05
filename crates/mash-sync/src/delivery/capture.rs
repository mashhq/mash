//! Bounded canonical upload capture from the six concrete native history adapters.
use super::{Checkpoint, Queue};
use crate::{AppError, attachments, redaction};
use mash_silver::{
    Chat, NormalizedMessage,
    ingestion::{self, Command, Source, Stamp},
};
use std::collections::VecDeque;

const CHUNK_BYTES: usize = 8 * 1024 * 1024;
const CHUNK_MESSAGES: usize = 128;

pub fn enqueue(
    queue: &mut Queue,
    scan: String,
    attempt: String,
    chat: Chat,
    stamp: Stamp,
    attachments: attachments::Configuration,
    policy: redaction::Policy,
) -> Result<(), AppError> {
    let source = Source::from_native(chat.provider, &chat.source);
    let mut metadata = ingestion::Chat::from_parsed(&chat)?;
    for text in [
        &mut metadata.title,
        &mut metadata.project,
        &mut metadata.repository,
    ]
    .into_iter()
    .chain(
        metadata
            .subagent
            .iter_mut()
            .flat_map(|subagent| [&mut subagent.label, &mut subagent.role]),
    )
    .flatten()
    {
        *text = policy.text(&redaction::private(text));
    }
    let header = Command::BeginSource {
        scan,
        attempt: attempt.clone(),
        source: source.clone(),
        stamp: stamp.clone(),
        chat: Box::new(metadata),
    };
    let capture = Capture {
        header: Some(header),
        attempt,
        lineage: chat.claude_lineage.unwrap_or_default().into_iter(),
        rows: chat.messages.into_rows()?,
        attachments,
        policy,
        pending: VecDeque::new(),
        offset: 0,
        finished: false,
        bytes: 0,
    };
    queue.enqueue(capture, Some(Checkpoint { source, stamp }))
}

struct Capture {
    header: Option<Command>,
    attempt: String,
    lineage: std::collections::btree_map::IntoIter<String, Option<String>>,
    rows: mash_silver::messages::OwnedRows,
    attachments: attachments::Configuration,
    policy: redaction::Policy,
    pending: VecDeque<Command>,
    offset: u64,
    finished: bool,
    bytes: u64,
}

impl Capture {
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
            .take(ingestion::MAX_CHUNK_MESSAGES)
            .collect::<mash_silver::claude::Lineage>();
        if !parents.is_empty() {
            return Ok(Some(Command::AppendLineage {
                attempt: self.attempt.clone(),
                parents,
            }));
        }
        let mut messages = Vec::new();
        let mut bytes = 0;
        while messages.len() < CHUNK_MESSAGES && bytes < CHUNK_BYTES {
            let Some(message) = self.rows.next() else {
                break;
            };
            let mut message = message?;
            self.prepare(&mut message)?;
            bytes += serde_json::to_vec(&message)
                .map_err(|_| AppError::internal("could not measure captured message"))?
                .len();
            messages.push(message);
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

    fn prepare(&mut self, message: &mut NormalizedMessage) -> Result<(), AppError> {
        message.content = self.policy.text(&redaction::private(&message.content));
        if let Some(text) = &mut message.dialogue_text {
            *text = self.policy.text(&redaction::private(text));
        }
        message
            .tools
            .map_strings(|text| self.policy.text(&redaction::private(text)));
        if message.attachments.is_empty() {
            return Ok(());
        }
        let mut builder = tempfile::Builder::new();
        builder.prefix("mash-upload-attachments-");
        mash_model::platform::private_tempdir(&mut builder);
        let scratch = builder.tempdir().map_err(AppError::io)?;
        let mut metadata = attachments::retain(
            scratch.path(),
            &self.attachments,
            &message.id,
            &message.attachments,
        )?;
        self.policy.attachments(&mut metadata);
        for item in &mut metadata {
            if item.availability == attachments::Availability::Retained {
                if self.attachments.share_files {
                    let data = attachments::read(scratch.path(), item)?;
                    self.pending.push_back(Command::AppendAttachment {
                        attempt: self.attempt.clone(),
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
        Ok(())
    }
}

impl Iterator for Capture {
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
