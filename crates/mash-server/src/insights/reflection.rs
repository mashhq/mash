//! Period identity and dialogue selected from already-authorized masked history.
pub(super) mod checks;
pub(super) mod context_size;
pub(in crate::insights) mod documents;
mod execution;
mod facts;
mod footprint;
pub(super) mod forget;
pub(super) mod forget_request;
mod friction;
mod habits;
pub(super) mod history;
pub(super) mod input;
pub(super) mod lifecycle;
mod lineage;
mod memory;
pub(super) mod period;
mod reads;
mod sample;
mod sections;
mod selection;
mod service;
pub(super) use service::Request;
mod store;
#[cfg(test)]
mod tests;

use super::analysis::{prepare, topics};
pub(super) use topics::Work;

#[derive(Debug)]
pub(super) enum Error {
    Work(topics::Error),
    InvalidPeriod(&'static str),
    InvalidDataset(&'static str),
    CalendarRange,
}
pub(super) type Result<T> = std::result::Result<T, Error>;
impl std::fmt::Display for Error {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Work(error) => write!(formatter, "reflection work stopped: {error:?}"),
            Self::InvalidPeriod(message) | Self::InvalidDataset(message) => {
                formatter.write_str(message)
            }
            Self::CalendarRange => formatter
                .write_str("reflection date is outside the supported calendar conversion range"),
        }
    }
}
impl From<topics::Error> for Error {
    fn from(error: topics::Error) -> Self {
        Self::Work(error)
    }
}
impl From<prepare::Failure> for Error {
    fn from(error: prepare::Failure) -> Self {
        match error {
            prepare::Failure::Work(error) => Self::Work(error),
            prepare::Failure::InvalidDataset(message) => Self::InvalidDataset(message),
            _ => Self::InvalidDataset("invalid reflection history"),
        }
    }
}

fn hex(bytes: &[u8]) -> String {
    use std::fmt::Write as _;
    bytes.iter().fold(
        String::with_capacity(bytes.len() * 2),
        |mut encoded, byte| {
            let _ = write!(encoded, "{byte:02x}");
            encoded
        },
    )
}

/// Hash actual typed JSON bytes with interruption checks during long strings.
pub(in crate::insights) fn hash_json(
    digest: &mut sha2::Sha256,
    value: &impl serde::Serialize,
    work: &Work<'_>,
) -> Result<()> {
    use sha2::Digest as _;
    struct Writer<'a, 'b> {
        digest: &'a mut sha2::Sha256,
        work: &'a Work<'b>,
    }
    impl std::io::Write for Writer<'_, '_> {
        fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
            for chunk in bytes.chunks(4096) {
                self.work
                    .check()
                    .map_err(|_| std::io::Error::other("reflection hash interrupted"))?;
                self.digest.update(chunk);
            }
            Ok(bytes.len())
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }
    let result = serde_json::to_writer(Writer { digest, work }, value);
    work.check()?;
    result.map_err(|_| Error::InvalidDataset("reflection identity serialization failed"))
}
