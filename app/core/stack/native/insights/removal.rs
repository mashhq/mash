//! Removing the Insights runtime: for `mash insights uninstall`, which
//! keeps the service running without it, and for `mash uninstall`.
use super::super::install::PYTHON;
use super::super::layout::Layout;
use super::{MANIFEST, apply, manifest, others, settings, size};
use crate::AppError;
use crate::core::stack::Host;
use crate::core::stack::insights::{Outcome, Response};
use std::path::PathBuf;
use std::time::Instant;

/// Everything the install put on disk. Saved reports are data and stay.
fn installed_paths(layout: &Layout) -> Vec<PathBuf> {
    let programs = layout.programs();
    let mut paths = others(layout, &[]);
    paths.push(programs.join(PYTHON));
    for entry in std::fs::read_dir(&programs).into_iter().flatten().flatten() {
        if entry.file_name().to_string_lossy().starts_with("uv-") {
            paths.push(entry.path());
        }
    }
    paths
}

/// Remove the runtime's files without touching a running service: for
/// `mash uninstall`, which has stopped it.
pub(in crate::core::stack) fn remove_files(layout: &Layout) {
    let _ = std::fs::remove_dir_all(layout.insights());
    for path in installed_paths(layout) {
        let _ = std::fs::remove_dir_all(path);
    }
}

/// Remove the runtime and have a running service go on without it.
pub(in crate::core::stack) async fn uninstall(host: &Host) -> Result<Response, AppError> {
    const AGAIN: &str = "mash insights uninstall";
    let began = Instant::now();
    let layout = Layout::new(&host.directory);
    let programs = layout.programs();
    let recorded = manifest(&layout);
    let paths = installed_paths(&layout);
    let mut response = Response {
        outcome: Outcome::NotInstalled,
        ..Response::included()
    };
    if recorded.is_none() && !paths.iter().any(|path| path.exists()) {
        return Ok(response);
    }
    settings(host, AGAIN)?;
    let lock = super::super::start_lock(&layout)?;
    // First no longer recorded, so the owner that starts next runs without it.
    let _ = std::fs::remove_file(layout.insights().join(MANIFEST));
    let _ = std::fs::remove_file(layout.insights().join(super::build::FAILED));
    response.restarted = apply(host, &layout, AGAIN, false).await?;
    response.python_bytes = size(&programs.join(PYTHON));
    response.uv_bytes = paths
        .iter()
        .filter(|path| path.starts_with(&programs) && !path.ends_with(PYTHON))
        .map(|path| size(path))
        .sum();
    response.environment_bytes = paths
        .iter()
        .filter(|path| !path.starts_with(&programs))
        .map(|path| size(path))
        .sum();
    crate::blocking(move || {
        for path in paths {
            if path.exists() {
                std::fs::remove_dir_all(&path).map_err(AppError::io)?;
            }
        }
        Ok(())
    })
    .await?;
    drop(lock);
    response.outcome = Outcome::Removed;
    response.elapsed_ms = crate::progress::milliseconds(began);
    Ok(response)
}
