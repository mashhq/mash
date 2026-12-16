//! Writing one JSON value as a line of a command's output.
use crate::AppError;
use serde::Serialize;
use std::io::{self, Write};

/// Internal code for a closed output stream; never reported as an exit status.
pub const BROKEN_PIPE: i32 = -1;

pub fn write_json<T: Serialize>(writer: &mut dyn Write, value: &T) -> Result<(), AppError> {
    let closed = |mut error: AppError, kind: Option<io::ErrorKind>| {
        if kind == Some(io::ErrorKind::BrokenPipe) {
            error.code = BROKEN_PIPE;
        }
        error
    };
    serde_json::to_writer(&mut *writer, value).map_err(|error| {
        closed(
            AppError::internal(format!("failed to serialize response: {error}")),
            error.io_error_kind(),
        )
    })?;
    writeln!(writer).map_err(|error| {
        closed(
            AppError::internal(format!("failed to write response: {error}")),
            Some(error.kind()),
        )
    })
}
