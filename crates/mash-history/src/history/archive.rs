//! Streaming, versioned canonical history archives.
use crate::{AppError, shared::protocol::archive as protocol};

mod exporting;
mod format;
mod importing;
mod memory;
mod projects;
mod sources;
#[cfg(test)]
mod tests;

fn invalid(message: &str) -> AppError {
    AppError::usage(format!("invalid history archive: {message}"))
}

fn io_error(error: std::io::Error) -> AppError {
    // A spool file that cannot be read or written is a failure on this
    // machine (a full or vanished temp volume is the production case),
    // not a defect in the request, and the OS reason is the difference
    // between a retry and a report: carry it.
    AppError::internal(format!("history archive file could not be read or written: {error}"))
}
