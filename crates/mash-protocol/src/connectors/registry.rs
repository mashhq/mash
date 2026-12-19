//! Publish verified package revisions as one atomic change to the local registry.
use super::{manifest, signed};
use crate::{
    AppError,
    config::{ConfiguredConnector, SignedConnector},
};
use mash_model::{
    platform::durable,
    provider::{Provider, valid_exporter},
};
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, BTreeSet},
    path::{Path, PathBuf},
};

const FILE: &str = "registry.toml";
const DIRECTORY: &str = "connector-packages";
const PREFIX: &str = "release-";
const MAX_BYTES: usize = 512 * 1024;
const MAX_PACKAGES: usize = 128;

pub mod staged;

#[cfg(test)]
mod tests;

#[derive(Default, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Registry {
    packages: BTreeMap<String, Entry>,
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Entry {
    directory: String,
    publisher_key: String,
    metadata_digest: String,
    revision: u32,
    roots: Vec<PathBuf>,
}

#[derive(Debug, Serialize, schemars::JsonSchema)]
pub struct Installed {
    pub id: String,
    pub revision: u32,
    pub roots: Vec<PathBuf>,
}

fn read(store: &Path) -> Result<Registry, AppError> {
    let bytes = match durable::read(&store.join(FILE), MAX_BYTES) {
        Ok(bytes) => bytes,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            return Ok(Registry::default());
        }
        Err(error) => return Err(AppError::io(error)),
    };
    let invalid = || AppError::configuration("invalid connector package registry");
    let text = std::str::from_utf8(&bytes).map_err(|_| invalid())?;
    let registry: Registry = toml::from_str(text).map_err(|_| invalid())?;
    if registry.packages.len() > MAX_PACKAGES
        || registry.packages.iter().any(|(id, entry)| {
            !valid_exporter(id)
                || !entry.directory.strip_prefix(PREFIX).is_some_and(|tail| {
                    !tail.is_empty() && tail.bytes().all(|byte| byte.is_ascii_alphanumeric())
                })
        })
    {
        return Err(invalid());
    }
    Ok(registry)
}

pub fn merge(
    queue: &Path,
    mut configured: BTreeMap<String, ConfiguredConnector>,
) -> Result<BTreeMap<String, ConfiguredConnector>, AppError> {
    let store = queue.join(DIRECTORY);
    for (id, entry) in read(&store)?.packages {
        let (legacy_inbox, runtime_paths) = configured.remove(&id).map_or_else(
            || (None, Vec::new()),
            |entry| (entry.legacy_inbox, entry.runtime_paths),
        );
        configured.insert(
            id,
            ConfiguredConnector {
                package: store.join(entry.directory),
                roots: entry.roots,
                runtime_paths,
                legacy_inbox,
                signed: Some(SignedConnector {
                    publisher_key: entry.publisher_key,
                    revision: entry.revision,
                    metadata_digest: entry.metadata_digest,
                }),
            },
        );
    }
    Ok(configured)
}

pub fn install(
    queue: &Path,
    source: &Path,
    key_path: &Path,
    roots: Vec<PathBuf>,
) -> Result<Installed, AppError> {
    let key = signed::public_key(key_path)?;
    let release = signed::metadata(source, &key)?;
    validate_roots(&release.id, &roots)?;
    let store = queue.join(DIRECTORY);
    let _lock = lock(&store)?;
    let registry = read(&store)?;
    if registry.packages.contains_key(&release.id) {
        return Err(AppError::conflict(
            "connector is already installed; use connectors update",
        ));
    }
    activate(&store, source, &release.id, key, roots, registry, None)
}

fn validate_roots(id: &str, roots: &[PathBuf]) -> Result<(), AppError> {
    match id.parse::<Provider>() {
        Ok(Provider::Custom) => {
            return Err(AppError::configuration("custom is a reserved connector ID"));
        }
        Ok(_) if !roots.is_empty() => {
            return Err(AppError::configuration(
                "shipped reader packages use source folders already configured for that provider",
            ));
        }
        Err(_)
            if roots.is_empty()
                || roots.iter().any(|root| !root.is_absolute())
                || roots.iter().collect::<BTreeSet<_>>().len() != roots.len() =>
        {
            return Err(AppError::configuration(
                "supply distinct absolute connector source folders",
            ));
        }
        _ => {}
    }
    Ok(())
}

pub fn update(queue: &Path, id: &str, source: &Path) -> Result<Installed, AppError> {
    let store = queue.join(DIRECTORY);
    let _lock = lock(&store)?;
    let registry = read(&store)?;
    let installed = registry
        .packages
        .get(id)
        .ok_or_else(|| AppError::configuration("connector has no installed signed package"))?;
    activate(
        &store,
        source,
        id,
        installed.publisher_key.clone(),
        installed.roots.clone(),
        registry,
        None,
    )
}

fn lock(store: &Path) -> Result<mash_model::file_lock::FileLock, AppError> {
    durable::directory(store).map_err(AppError::io)?;
    durable::lock(&store.join("registry.lock"))
        .map_err(AppError::io)?
        .ok_or_else(|| AppError::conflict("another process is changing connector packages"))
}

fn activate(
    store: &Path,
    source: &Path,
    id: &str,
    publisher_key: String,
    roots: Vec<PathBuf>,
    mut registry: Registry,
    reviewed_digest: Option<&str>,
) -> Result<Installed, AppError> {
    if !registry.packages.contains_key(id) && registry.packages.len() >= MAX_PACKAGES {
        return Err(AppError::configuration(
            "too many installed connector packages",
        ));
    }
    let staged = tempfile::Builder::new()
        .prefix(PREFIX)
        .tempdir_in(store)
        .map_err(AppError::io)?;
    let (release, metadata_digest) = signed::stage(source, staged.path(), &publisher_key)?;
    if reviewed_digest.is_some_and(|expected| expected != metadata_digest) {
        return Err(AppError::conflict(
            "staged package changed; review it again",
        ));
    }
    if release.id != id {
        return Err(AppError::configuration(
            "package declares a different connector ID",
        ));
    }
    if registry
        .packages
        .get(id)
        .is_some_and(|entry| entry.revision >= release.revision)
    {
        return Err(AppError::conflict(
            "update must have a newer signed revision",
        ));
    }
    let connectors = manifest::load(staged.path())?;
    if connectors.len() != 1 || connectors[0].id != id {
        return Err(AppError::configuration(
            "package must declare exactly its signed connector ID",
        ));
    }
    let directory = staged
        .path()
        .file_name()
        .and_then(|name| name.to_str())
        .ok_or_else(|| AppError::internal("could not name connector package directory"))?
        .to_owned();
    registry.packages.insert(
        id.to_owned(),
        Entry {
            directory,
            publisher_key,
            metadata_digest,
            revision: release.revision,
            roots: roots.clone(),
        },
    );
    let contents = toml::to_string(&registry)
        .map_err(|_| AppError::internal("could not encode connector registry"))?;
    if contents.len() > MAX_BYTES {
        return Err(AppError::configuration(
            "connector registry exceeds its byte limit",
        ));
    }
    // Keep older immutable revisions available to an in-flight reader.
    // A crash before publishing leaves only an unreferenced package directory.
    mash_model::platform::sync_directory(&staged.keep()).map_err(AppError::io)?;
    durable::replace(&store.join(FILE), contents.as_bytes()).map_err(AppError::io)?;
    Ok(Installed {
        id: id.to_owned(),
        revision: release.revision,
        roots,
    })
}
