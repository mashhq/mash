//! Retain exactly the two previous executables and their launch pointer.
use crate::{AppError, platform};
use std::{
    os::unix::fs::PermissionsExt as _,
    path::{Path, PathBuf},
};

#[derive(serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Release {
    launch: PathBuf,
    directory: PathBuf,
    inventory: platform::snapshot::Inventory,
}

impl Release {
    pub(super) fn inspect(program: &Path) -> Result<Self, AppError> {
        let parent = program
            .parent()
            .ok_or_else(|| AppError::usage("previous executable needs a parent"))?
            .canonicalize()
            .map_err(AppError::io)?;
        if program.file_name() != Some(std::ffi::OsStr::new("mash")) {
            return Err(AppError::usage("previous executable must be named mash"));
        }
        let launch = parent.join("mash");
        let resolved = launch.canonicalize().map_err(AppError::io)?;
        if resolved.file_name() != Some(std::ffi::OsStr::new("mash")) {
            return Err(AppError::usage(
                "previous launch pointer must resolve to mash",
            ));
        }
        let directory = resolved
            .parent()
            .ok_or_else(|| AppError::usage("previous release needs a directory"))?
            .to_owned();
        pair(&directory)?;
        let inventory = platform::snapshot::inspect(&directory, &[]).map_err(AppError::io)?;
        Ok(Self {
            launch,
            directory,
            inventory,
        })
    }

    pub(super) fn bytes(&self) -> u64 {
        self.inventory.bytes
    }

    pub(super) fn capture(&self, job: &Path) -> Result<(), AppError> {
        let target = job.join("release");
        let copied =
            platform::snapshot::copy(&self.directory, &target, &[]).map_err(AppError::io)?;
        if copied != self.inventory
            || platform::snapshot::inspect(&target, &[]).map_err(AppError::io)? != self.inventory
        {
            return Err(AppError::configuration(
                "previous executable copy changed during backup",
            ));
        }
        Ok(())
    }

    pub(super) fn verify(&self, job: &Path) -> Result<(), AppError> {
        pair(&job.join("release"))?;
        if platform::snapshot::inspect(&job.join("release"), &[]).map_err(AppError::io)?
            != self.inventory
        {
            return Err(AppError::configuration(
                "previous executable backup is invalid",
            ));
        }
        Ok(())
    }

    pub(super) fn installed(&self, job: &Path) -> Result<(), AppError> {
        self.verify(job)?;
        if self.launch.canonicalize().map_err(AppError::io)? != self.directory.join("mash") {
            return Err(AppError::conflict(
                "restore the previous Mash launch pointer before finalizing",
            ));
        }
        pair(&self.directory)?;
        if platform::snapshot::inspect(&self.directory, &[]).map_err(AppError::io)?
            != self.inventory
        {
            return Err(AppError::conflict(
                "previous Mash executables do not match the retained backup",
            ));
        }
        Ok(())
    }
}

fn pair(directory: &Path) -> Result<(), AppError> {
    if !std::fs::symlink_metadata(directory)
        .map_err(AppError::io)?
        .is_dir()
    {
        return Err(AppError::configuration("release must be a real directory"));
    }
    let entries = std::fs::read_dir(directory)
        .map_err(AppError::io)?
        .collect::<Result<Vec<_>, _>>()
        .map_err(AppError::io)?;
    // A release also carries the connector readers its executables run, in a
    // connectors directory beside them. Anything else is not the release.
    if entries.len() > 3
        || entries.iter().any(|entry| {
            let name = entry.file_name();
            name != "mash" && name != "mash-server" && name != "connectors"
        })
    {
        return Err(AppError::configuration(
            "previous release directory must contain only mash, mash-server and connectors",
        ));
    }
    match std::fs::symlink_metadata(directory.join("connectors")) {
        Ok(metadata) => {
            if !metadata.is_dir() {
                return Err(AppError::configuration(
                    "previous release connectors must be a real directory",
                ));
            }
        }
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
        Err(error) => return Err(AppError::io(error)),
    }
    for name in ["mash", "mash-server"] {
        let metadata = std::fs::symlink_metadata(directory.join(name)).map_err(AppError::io)?;
        if !metadata.is_file() || metadata.permissions().mode() & 0o111 == 0 {
            return Err(AppError::configuration(
                "previous Mash programs must be regular executable files",
            ));
        }
    }
    Ok(())
}
