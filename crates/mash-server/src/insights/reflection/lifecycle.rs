//! Saved prose is judged against canonical facts; paid scores have their own life.
mod cache;
mod judge;
pub(super) mod scores;
pub(super) use cache::Cache;
pub(super) use judge::Judging;
#[cfg(test)]
pub(super) use judge::removed;

use super::{Work, checks, store, topics};
use mash_protocol::insights::reflection::{Reflection, StaleReason, Writeup, WriteupState};

#[derive(Debug)]
pub(super) enum Error {
    History(super::Error),
    Store(store::Error),
    Checks(checks::Error),
    ReportsUnavailable,
}
pub(super) type Result<T> = std::result::Result<T, Error>;
impl std::fmt::Display for Error {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::History(error) | Self::Checks(checks::Error::History(error)) => {
                error.fmt(formatter)
            }
            Self::Store(error) => error.fmt(formatter),
            Self::Checks(checks::Error::InvalidWriteup(message)) => formatter.write_str(message),
            Self::ReportsUnavailable => {
                formatter.write_str("Saved report storage is not configured.")
            }
        }
    }
}
impl From<super::Error> for Error {
    fn from(error: super::Error) -> Self {
        Self::History(error)
    }
}
impl From<store::Error> for Error {
    fn from(error: store::Error) -> Self {
        Self::Store(error)
    }
}
impl From<checks::Error> for Error {
    fn from(error: checks::Error) -> Self {
        Self::Checks(error)
    }
}
impl From<topics::Error> for Error {
    fn from(error: topics::Error) -> Self {
        Self::History(error.into())
    }
}

/// No facts clone: the caller moves its measured Context into the response.
pub(super) struct Prose {
    pub writeup: Option<Box<Writeup>>,
    pub state: WriteupState,
    pub reason: Option<StaleReason>,
    pub saved_at: Option<String>,
}
impl Prose {
    fn none() -> Self {
        Self {
            writeup: None,
            state: WriteupState::None,
            reason: None,
            saved_at: None,
        }
    }
    pub(super) fn with_context(
        self,
        context: mash_protocol::insights::reflection::Context,
    ) -> Reflection {
        Reflection {
            context: Box::new(context),
            writeup: self.writeup,
            writeup_state: self.state,
            stale_reason: self.reason,
            saved_at: self.saved_at,
        }
    }
}

/// Reserve other live values before calling a component that admits its own.
pub(super) fn remaining<'a>(work: &Work<'a>, held: usize) -> store::Result<Work<'a>> {
    work.check()?;
    Ok(Work {
        deadline: work.deadline,
        cancelled: work.cancelled,
        max_bytes: work
            .max_bytes
            .checked_sub(held)
            .ok_or(topics::Error::Budget)?,
    })
}

pub(super) fn nodes_bytes(nodes: Option<&Vec<String>>, work: &Work<'_>) -> store::Result<usize> {
    let mut size = super::context_size::Size::new(0, work)?;
    if let Some(nodes) = nodes {
        size.strings(nodes)?;
    }
    Ok(size.bytes)
}

#[cfg(test)]
mod tests;
