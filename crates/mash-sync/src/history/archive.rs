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

fn io_error(_: std::io::Error) -> AppError {
    AppError::usage("history archive file could not be read or written")
}
