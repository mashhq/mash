use super::journal_path;
use crate::platform::durable;
use serde::{Deserialize, Serialize};
use std::{
    io,
    path::{Path, PathBuf},
};

use super::super::grants::{FileIdentity, GrantTarget};

const MAX_BYTES: usize = 1024 * 1024;

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Grant {
    path: PathBuf,
    identity: FileIdentity,
}

pub(super) fn record(profile: &Path, path: PathBuf, identity: FileIdentity) -> io::Result<()> {
    let journal = journal_path(profile);
    let mut grants = read(&journal)?;
    grants.push(Grant { path, identity });
    let bytes = serde_json::to_vec(&grants)?;
    if bytes.len() > MAX_BYTES {
        return Err(io::Error::other(
            "connector grant journal exceeds its byte limit",
        ));
    }
    durable::replace(&journal, &bytes)
}

pub(super) fn recover(profile: &Path, sid: &str) -> io::Result<()> {
    let journal = journal_path(profile);
    for grant in read(&journal)?.into_iter().rev() {
        let target = GrantTarget::open(&grant.path)?;
        if target.identity()? != grant.identity {
            return Err(io::Error::other(
                "connector grant target was replaced before permissions could be recovered",
            ));
        }
        target.revoke_read(sid)?;
    }
    durable::remove_file(&journal)
}

fn read(path: &Path) -> io::Result<Vec<Grant>> {
    match durable::read(path, MAX_BYTES) {
        Ok(bytes) => serde_json::from_slice(&bytes).map_err(Into::into),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(Vec::new()),
        Err(error) => Err(error),
    }
}
