//! The Git checkout a directory belongs to, read with the user's own `git`.
use std::path::Path;
use std::time::Duration;

/// A checkout's top directory and the address of its `origin` remote.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Checkout {
    pub toplevel: String,
    pub origin: Option<String>,
}

/// The checkout holding `directory`, or none when it is not in one, `git` is
/// missing or it does not answer within a second.
pub async fn of(directory: &Path) -> Option<Checkout> {
    let toplevel = git(directory, &["rev-parse", "--show-toplevel"]).await?;
    let origin = git(
        Path::new(&toplevel),
        &["config", "--get", "remote.origin.url"],
    )
    .await;
    Some(Checkout { toplevel, origin })
}

async fn git(directory: &Path, arguments: &[&str]) -> Option<String> {
    let command = tokio::process::Command::new("git")
        .args(arguments)
        .current_dir(directory)
        .stdin(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .kill_on_drop(true)
        .output();
    let output = tokio::time::timeout(Duration::from_secs(1), command)
        .await
        .ok()?
        .ok()?;
    let text = String::from_utf8(output.stdout).ok()?.trim().to_owned();
    (output.status.success() && !text.is_empty()).then_some(text)
}
