//! Exclusive boundary for work that requires the complete native stack stopped.
use super::super::{
    layout::Layout,
    state::{Phase, State},
};
use crate::{AppError, platform};
use mash_model::file_lock::FileLock;
use std::path::Path;

/// Keep all three existing lock-file inodes in place during filesystem work.
pub(super) struct Stopped {
    _start: FileLock,
    _deployment: FileLock,
    _owner: FileLock,
}

impl Stopped {
    pub(super) fn acquire(directory: &Path) -> Result<Self, AppError> {
        Self::locked(directory, false)
    }

    pub(super) fn after_restore(directory: &Path) -> Result<Self, AppError> {
        Self::locked(directory, true)
    }

    fn locked(directory: &Path, restoring: bool) -> Result<Self, AppError> {
        let layout = Layout::new(directory);
        let settings =
            std::fs::read_to_string(directory.join(crate::SETTINGS)).map_err(AppError::io)?;
        if crate::files::setting(&settings, "MASH_RUNTIME") != Some("native") {
            return Err(AppError::configuration(
                "deployment operation requires a native service",
            ));
        }
        let start = if restoring {
            crate::native::start_lock_unchecked(&layout)?
        } else {
            crate::native::start_lock(&layout)?
        };
        let deployment = platform::durable::lock(&layout.root.join("deployment.lock"))
            .map_err(AppError::io)?
            .ok_or_else(|| AppError::conflict("another deployment operation is in progress"))?;
        let owner = std::fs::OpenOptions::new()
            .read(true)
            .write(true)
            .open(layout.lock())
            .map_err(AppError::io)?;
        let owner = FileLock::try_exclusive(owner)
            .map_err(AppError::io)?
            .ok_or_else(|| AppError::conflict("stop the native owner before deployment"))?;
        let bytes = platform::durable::read(&layout.state(), 64 * 1024).map_err(AppError::io)?;
        let state: State = serde_json::from_slice(&bytes)
            .map_err(|_| AppError::configuration("native stop state is invalid"))?;
        if platform::daemon::alive(state.pid)
            || state.children.is_empty()
            || state
                .children
                .iter()
                .any(|child| child.phase != Phase::Stopped || child.pid.is_some())
        {
            return Err(AppError::conflict(
                "native owner and every child must be stopped before deployment",
            ));
        }
        Ok(Self {
            _start: start,
            _deployment: deployment,
            _owner: owner,
        })
    }
}
