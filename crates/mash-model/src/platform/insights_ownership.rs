//! One explicit ownership handoff for the Compose-owned Insights volume.
//! Runtime processes never gain privileges; both writers must be stopped first.
use std::io;

#[derive(Debug, serde::Serialize)]
pub struct Receipt {
    pub version: u8,
    pub owner: u32,
    pub entries: usize,
    pub changed: usize,
}

#[cfg(target_os = "linux")]
mod linux;

/// Fixed mount only: this is not a general path-taking chown operation.
pub fn run() -> io::Result<Receipt> {
    #[cfg(target_os = "linux")]
    return linux::run();
    #[cfg(not(target_os = "linux"))]
    Err(io::Error::new(
        io::ErrorKind::Unsupported,
        "Insights volume ownership handoff requires its Linux maintenance container",
    ))
}
