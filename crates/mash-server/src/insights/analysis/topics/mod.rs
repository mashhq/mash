//! Genuine NMF numerical pipeline, pending the authorized service dispatcher.
//! The supplied-factor kernel is private; it is not an alternate public analysis API.
mod decompose;
pub(super) mod discover;
mod initialize;
mod lda;
#[path = "../matrix.rs"]
pub(super) mod matrix;
mod nmf;
mod random;
#[path = "../stopwords.rs"]
mod stopwords;
mod support;
pub(crate) mod unicode;
#[path = "../vocabulary.rs"]
#[cfg(test)]
mod vocabulary;

use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Instant;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Error {
    Cancelled,
    Deadline,
    Budget,
    Invalid(&'static str),
}

pub(crate) type Result<T> = std::result::Result<T, Error>;

/// Request-owned cooperative work bound; never reads configuration or starts threads.
pub(crate) struct Work<'a> {
    pub(crate) deadline: Instant,
    pub(crate) cancelled: &'a AtomicBool,
    pub(crate) max_bytes: usize,
}

impl Work<'_> {
    pub(crate) fn check(&self) -> Result<()> {
        if self.cancelled.load(Ordering::Relaxed) {
            return Err(Error::Cancelled);
        }
        if Instant::now() >= self.deadline {
            return Err(Error::Deadline);
        }
        Ok(())
    }

    pub(crate) fn allocation(&self, bytes: usize) -> Result<()> {
        self.check()?;
        if bytes > self.max_bytes {
            return Err(Error::Budget);
        }
        Ok(())
    }

    #[cfg(test)]
    pub(crate) fn elements(&self, rows: usize, columns: usize) -> Result<usize> {
        let count = rows.checked_mul(columns).ok_or(Error::Budget)?;
        self.allocation(count.checked_mul(size_of::<f64>()).ok_or(Error::Budget)?)?;
        Ok(count)
    }
}

#[cfg(test)]
mod tests;
