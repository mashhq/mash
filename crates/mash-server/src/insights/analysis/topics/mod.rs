//! Shared bounded analytical work and Unicode handling, also used by reflection.
//! Keep this original module path while its active consumers share these types.
#[path = "../csr.rs"]
#[cfg(test)]
mod csr;
#[path = "../matrix.rs"]
#[cfg(test)]
pub(super) mod matrix;
#[path = "../stopwords.rs"]
#[cfg(test)]
mod stopwords;
pub(crate) mod unicode;
#[path = "../vocabulary.rs"]
#[cfg(test)]
pub(super) mod vocabulary;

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
