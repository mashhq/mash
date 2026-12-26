//! What remains of the Codex store module after the Rust readers were
//! removed: the typed `ThreadItem` dialogue shapes. The paginated
//! store itself is read by the Python connector (connector-sdk); the
//! item shapes stay because canonical-history tool activity is
//! restored from them (see `mash-history`).

pub mod items;

/// The state database that sits beside a Codex thread-history database.
pub fn state_path(path: &std::path::Path) -> std::path::PathBuf {
    path.with_file_name("state_5.sqlite")
}

pub(crate) fn invalid(message: &str) -> crate::AppError {
    crate::AppError::configuration(format!("Codex paginated history: {message}"))
}
