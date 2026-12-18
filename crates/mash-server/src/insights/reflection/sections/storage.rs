//! Released written-section files share reflection validation and work bounds.
mod adoption;
mod bounds;
mod codec;
mod files;
mod forget;
mod lifecycle;
#[cfg(test)]
mod tests;

use super::super::{Work, checks, store, topics};
use std::{io, path::PathBuf};

const MAX_BYTES: usize = 2 * 1024 * 1024;
const MAX_SECTIONS: usize = 10_000;

pub(super) struct Store {
    directory: PathBuf,
}

#[derive(Debug)]
pub(super) enum StorageError {
    Work(topics::Error),
    Io(io::Error),
    Invalid(&'static str),
    Limit(&'static str),
    LockTimeout,
    Check(checks::Error),
}
type StorageResult<T> = Result<T, StorageError>;

impl From<topics::Error> for StorageError {
    fn from(error: topics::Error) -> Self {
        Self::Work(error)
    }
}
impl From<store::Error> for StorageError {
    fn from(error: store::Error) -> Self {
        match error {
            store::Error::Work(error) => Self::Work(error),
            store::Error::Io(error) => Self::Io(error),
            store::Error::LockTimeout => Self::LockTimeout,
            store::Error::ReflectionLimit(_) => Self::Limit("This written section is too large."),
            _ => Self::Invalid("The saved section cannot be read."),
        }
    }
}
impl From<io::Error> for StorageError {
    fn from(error: io::Error) -> Self {
        Self::Io(error)
    }
}
impl From<checks::Error> for StorageError {
    fn from(error: checks::Error) -> Self {
        Self::Check(error)
    }
}
impl std::fmt::Display for StorageError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Work(error) => write!(formatter, "section work stopped: {error:?}"),
            Self::Io(error) => write!(formatter, "section filesystem error: {error}"),
            Self::Invalid(message) | Self::Limit(message) => formatter.write_str(message),
            Self::LockTimeout => formatter.write_str("Written section storage is busy."),
            Self::Check(error) => write!(formatter, "section validation failed: {error:?}"),
        }
    }
}
impl From<super::super::Error> for StorageError {
    fn from(error: super::super::Error) -> Self {
        Self::from(store::Error::from(error))
    }
}
