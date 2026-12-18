//! Released written-section files share reflection validation and work bounds.
#[cfg(test)]
mod adoption;
#[cfg(test)]
mod bounds;
mod codec;
mod files;
mod forget;
#[cfg(test)]
mod lifecycle;
#[cfg(test)]
mod tests;
#[cfg(test)]
pub(super) use bounds::saved as retained_bytes;
#[cfg(test)]
pub(super) use lifecycle::Sources;

#[cfg(test)]
use super::super::checks;
use super::super::{Work, store, topics};
pub(in crate::insights::reflection) use forget::forget;
use std::{io, path::PathBuf};

const MAX_BYTES: usize = 2 * 1024 * 1024;
#[cfg(test)]
const MAX_SECTIONS: usize = 10_000;

pub(super) struct Store {
    directory: PathBuf,
}

#[derive(Debug)]
pub(in crate::insights::reflection) enum StorageError {
    Work(topics::Error),
    Io(io::Error),
    Invalid(&'static str),
    #[cfg(test)]
    Limit(&'static str),
    LockTimeout,
    #[cfg(test)]
    Check(checks::Error),
}
pub(super) type StorageResult<T> = Result<T, StorageError>;

#[cfg(test)]
impl Store {
    pub(super) fn retained_bytes(&self, work: &Work<'_>) -> StorageResult<usize> {
        work.check()?;
        Ok(size_of::<Self>().saturating_add(self.directory.capacity()))
    }
}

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
            #[cfg(test)]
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
#[cfg(test)]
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
            Self::Invalid(message) => formatter.write_str(message),
            #[cfg(test)]
            Self::Limit(message) => formatter.write_str(message),
            Self::LockTimeout => formatter.write_str("Written section storage is busy."),
            #[cfg(test)]
            Self::Check(error) => write!(formatter, "section validation failed: {error:?}"),
        }
    }
}
impl From<super::super::Error> for StorageError {
    fn from(error: super::super::Error) -> Self {
        Self::from(store::Error::from(error))
    }
}
