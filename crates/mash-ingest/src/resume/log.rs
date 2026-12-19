//! Framed append state. Message bodies reuse the raw UTF-8 scratch format.
use crate::{AppError, messages, parsers::Logged};
use std::io::{self, Read};

const HEADER_BYTES: usize = 5;
const MAX_ENTRY_BYTES: u32 = 32 * 1024 * 1024;
const MESSAGE: u8 = 0;
const CLAUDE_IDENTITY: u8 = 1;

pub(super) fn encode(entries: &[Logged]) -> Result<Vec<u8>, AppError> {
    let mut encoded = Vec::new();
    for entry in entries {
        let start = encoded.len();
        encoded.resize(start + HEADER_BYTES, 0);
        let kind = match entry {
            Logged::Message(message) => {
                messages::write_record(&mut encoded, message)?;
                MESSAGE
            }
            Logged::Claude(entry) => {
                serde_json::to_writer(&mut encoded, entry).map_err(cache_error)?;
                CLAUDE_IDENTITY
            }
        };
        let length = u32::try_from(encoded.len() - start - HEADER_BYTES).map_err(cache_error)?;
        if length > MAX_ENTRY_BYTES {
            return Err(invalid());
        }
        encoded[start] = kind;
        encoded[start + 1..start + HEADER_BYTES].copy_from_slice(&length.to_le_bytes());
    }
    Ok(encoded)
}

pub(super) struct Entries<R> {
    pub(super) reader: R,
    pub(super) remaining: u64,
}

impl<R: Read> Entries<R> {
    fn read_entry(&mut self) -> Result<Logged, AppError> {
        let mut header = [0; HEADER_BYTES];
        self.reader.read_exact(&mut header).map_err(AppError::io)?;
        let [kind, bytes @ ..] = header;
        let length = u32::from_le_bytes(bytes);
        if length > MAX_ENTRY_BYTES {
            return Err(invalid());
        }
        self.remaining = self
            .remaining
            .checked_sub(HEADER_BYTES as u64 + u64::from(length))
            .ok_or_else(invalid)?;
        let mut payload = (&mut self.reader).take(length.into());
        let entry = match kind {
            MESSAGE => Logged::Message(Box::new(messages::read_record(
                &mut payload,
                length.into(),
            )?)),
            CLAUDE_IDENTITY => {
                let mut extend = Vec::new();
                payload.read_to_end(&mut extend).map_err(AppError::io)?;
                Logged::Claude(serde_json::from_slice(&extend).map_err(cache_error)?)
            }
            _ => return Err(invalid()),
        };
        if payload.limit() == 0 {
            Ok(entry)
        } else {
            Err(invalid())
        }
    }
}

impl<R: Read> Iterator for Entries<R> {
    type Item = Result<Logged, AppError>;

    fn next(&mut self) -> Option<Self::Item> {
        if self.remaining == 0 {
            return None;
        }
        let entry = self.read_entry();
        if entry.is_err() {
            self.remaining = 0;
        }
        Some(entry)
    }
}

fn cache_error(error: impl Into<Box<dyn std::error::Error + Send + Sync>>) -> AppError {
    AppError::io(io::Error::other(error))
}

fn invalid() -> AppError {
    AppError::io(io::Error::new(
        io::ErrorKind::InvalidData,
        "invalid reader cache entry",
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn damaged_frames_are_rejected_before_reading_the_declared_payload() {
        for length in [MAX_ENTRY_BYTES + 1, 200] {
            let mut data = vec![MESSAGE];
            data.extend(length.to_le_bytes());
            let mut entries = Entries {
                reader: data.as_slice(),
                remaining: data.len() as u64,
            };
            assert!(entries.next().unwrap().is_err());
            assert!(entries.next().is_none());
        }
    }
}
