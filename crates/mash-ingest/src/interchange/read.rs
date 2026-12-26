//! Decode only complete published prefixes, keeping incomplete writes out of history.
use super::format::{self, Header, MAX_BYTES, MAX_MESSAGES, Record, Snapshot};
use crate::{AppError, NormalizedMessage, message_context::MessageContext, role::Role};
use std::collections::HashSet;

pub struct Export {
    pub header: Header,
    pub messages: Vec<NormalizedMessage>,
    /// Includes only complete committed records in a log, not an unfinished tail.
    pub committed_bytes: u64,
}

/// A bounded snapshot or append log from one named exporter. Callers capture
/// and verify the source through the ordinary ingestion source-stamp boundary.
pub fn decode(bytes: &[u8], exporter: &str, append: bool) -> Result<Export, AppError> {
    if bytes.len() as u64 > MAX_BYTES {
        return Err(AppError::usage("interchange file exceeds 256 MiB"));
    }
    if append {
        return log(bytes, exporter);
    }
    let snapshot: Snapshot = serde_json::from_slice(bytes)
        .map_err(|error| AppError::usage(format!("invalid interchange snapshot: {error}")))?;
    snapshot.header.validate(exporter)?;
    let mut messages = snapshot.messages;
    validate(&mut messages, snapshot.header.version)?;
    Ok(Export {
        header: snapshot.header,
        messages,
        committed_bytes: bytes.len() as u64,
    })
}

fn log(bytes: &[u8], exporter: &str) -> Result<Export, AppError> {
    extend(bytes, exporter, None)
}

pub(super) fn extend(
    bytes: &[u8],
    exporter: &str,
    previous: Option<Export>,
) -> Result<Export, AppError> {
    let (mut header, mut messages, mut committed, mut position) = match previous {
        Some(previous) => {
            let count = previous.messages.len();
            let offset = usize::try_from(previous.committed_bytes)
                .map_err(|_| AppError::usage("inbox offset is out of range"))?;
            (
                Some(previous.header),
                previous.messages,
                Some((count, previous.committed_bytes)),
                offset,
            )
        }
        None => (None, Vec::new(), None, 0),
    };
    for line in bytes.split_inclusive(|byte| *byte == b'\n') {
        if line.last() != Some(&b'\n') {
            break;
        }
        position += line.len();
        let record: Record = serde_json::from_slice(line)
            .map_err(|error| AppError::usage(format!("invalid inbox log record: {error}")))?;
        match record {
            Record::Header(value) if header.is_none() && messages.is_empty() => {
                value.validate(exporter)?;
                header = Some(*value);
            }
            Record::Message { message } if header.is_some() => {
                if messages.len() == MAX_MESSAGES {
                    return Err(AppError::usage("inbox chat exceeds 100,000 messages"));
                }
                messages.push(*message);
            }
            Record::Commit { messages: count }
                if header.is_some() && count == messages.len() as u64 =>
            {
                committed = Some((messages.len(), position as u64));
            }
            _ => {
                return Err(AppError::usage(
                    "invalid inbox record order or commit count",
                ));
            }
        }
    }
    let header = header.ok_or_else(|| AppError::usage("inbox log has no header"))?;
    let (count, committed_bytes) =
        committed.ok_or_else(|| AppError::usage("inbox log has no complete prefix"))?;
    messages.truncate(count);
    validate(&mut messages, header.version)?;
    Ok(Export {
        header,
        messages,
        committed_bytes,
    })
}

fn validate(messages: &mut [NormalizedMessage], version: u32) -> Result<(), AppError> {
    let mut validation = MessageValidation::new(version);
    for message in messages {
        validation.check(message)?;
    }
    Ok(())
}

pub struct MessageValidation {
    version: u32,
    identities: HashSet<String>,
}

impl MessageValidation {
    pub fn new(version: u32) -> Self {
        Self {
            version,
            identities: HashSet::new(),
        }
    }

    pub fn check(&mut self, message: &mut NormalizedMessage) -> Result<(), AppError> {
        if self.identities.len() >= MAX_MESSAGES {
            return Err(AppError::usage("exported chat exceeds 100,000 messages"));
        }
        format::identifier(&message.id)?;
        if let Some(source) = &message.source {
            if self.version == 1 {
                return Err(AppError::usage(
                    "message source needs inbox format version 2",
                ));
            }
            source.validate()?;
        }
        let ordinal = i64::try_from(self.identities.len())
            .map_err(|_| AppError::usage("inbox chat exceeds the message limit"))?;
        if message.ordinal != ordinal || self.identities.contains(&message.id) {
            return Err(AppError::usage(
                "inbox message IDs repeat or ordinals are not consecutive",
            ));
        }
        if let MessageContext::Parent { id } = &message.context
            && !self.identities.contains(id)
        {
            return Err(AppError::usage(
                "inbox message parent must name an earlier message",
            ));
        }
        if matches!(message.role, Role::Other(_)) {
            return Err(AppError::usage("unsupported inbox message role"));
        }
        if message.content.len() > 4 * 1024 * 1024 {
            return Err(AppError::usage("inbox message text exceeds 4 MiB"));
        }
        if message.attachments.len() > crate::attachments::MAX_FILES {
            return Err(AppError::usage(
                "inbox message exceeds the attachment limit",
            ));
        }
        message.tools.validate()?;
        if !message.tools.tool_results.is_empty() && message.role != Role::Tool {
            return Err(AppError::usage(
                "inbox tool results need a separate tool-role message",
            ));
        }
        // Tool results are never dialogue, even when an exporter supplies an
        // incorrect dialogue override. The normal search path consumes this.
        if message.role == Role::Tool {
            message.dialogue_text = Some(String::new());
        }
        self.identities.insert(message.id.clone());
        Ok(())
    }
}
