//! Review and activate packages left in a node-local inbox by its operator.
use super::{DIRECTORY, Registry, activate, lock, read, signed, validate_roots};
use crate::AppError;
use mash_model::{
    platform::durable,
    provider::{Provider, ProviderRoots, valid_exporter},
};
use serde::{Deserialize, Serialize};
use std::{
    fs,
    path::{Path, PathBuf},
};

const OFFER_LIMIT: usize = 32;

#[derive(Debug, Serialize, schemars::JsonSchema)]
pub struct ConnectorOffer {
    pub id: String,
    pub revision: u32,
    pub installed_revision: Option<u32>,
    pub roots: Vec<PathBuf>,
    pub publisher_fingerprint: String,
    pub review: String,
}

#[derive(Debug, Serialize, schemars::JsonSchema)]
pub struct StagedConnectors {
    pub packages: Vec<ConnectorOffer>,
    pub rejected: Vec<RejectedConnectorOffer>,
}

#[derive(Debug, Serialize, schemars::JsonSchema)]
pub struct RejectedConnectorOffer {
    pub id: String,
    pub reason: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SourceFolders {
    roots: Vec<PathBuf>,
}

struct Offer {
    view: ConnectorOffer,
    source: PathBuf,
    key: String,
    roots: Vec<PathBuf>,
    digest: String,
}

pub fn list(
    queue: &Path,
    inbox: &Path,
    native: &ProviderRoots,
) -> Result<StagedConnectors, AppError> {
    let registry = read(&queue.join(DIRECTORY))?;
    let entries = is_directory(inbox)?
        .then(|| fs::read_dir(inbox))
        .transpose()
        .map_err(AppError::io)?;
    let mut list = StagedConnectors {
        packages: Vec::new(),
        rejected: Vec::new(),
    };
    for (count, entry) in entries.into_iter().flatten().enumerate() {
        if count == OFFER_LIMIT {
            return Err(AppError::configuration(
                "too many staged connector package entries",
            ));
        }
        let entry = entry.map_err(AppError::io)?;
        let name = entry.file_name();
        let Some(id) = name.to_str().filter(|id| valid_exporter(id)) else {
            continue;
        };
        if !entry.file_type().map_err(AppError::io)?.is_dir() {
            continue;
        }
        match inspect(&registry, inbox, native, id) {
            Ok(Some(offer)) => list.packages.push(offer.view),
            Ok(None) => {}
            Err(error) => list.rejected.push(RejectedConnectorOffer {
                id: id.to_owned(),
                reason: error.error.message,
            }),
        }
    }
    list.packages.sort_by(|left, right| left.id.cmp(&right.id));
    list.rejected.sort_by(|left, right| left.id.cmp(&right.id));
    Ok(list)
}

pub fn apply(
    queue: &Path,
    inbox: &Path,
    native: &ProviderRoots,
    id: &str,
    review: &str,
) -> Result<super::Installed, AppError> {
    let store = queue.join(DIRECTORY);
    let _lock = lock(&store)?;
    let registry = read(&store)?;
    let offer = inspect(&registry, inbox, native, id)?
        .filter(|offer| offer.view.review == review)
        .ok_or_else(|| AppError::conflict("staged package changed; review it again"))?;
    activate(
        &store,
        &offer.source,
        id,
        offer.key,
        offer.roots,
        registry,
        Some(&offer.digest),
    )
}

fn inspect(
    registry: &Registry,
    inbox: &Path,
    native: &ProviderRoots,
    id: &str,
) -> Result<Option<Offer>, AppError> {
    if !valid_exporter(id) {
        return Err(AppError::usage("invalid staged connector ID"));
    }
    let source = inbox.join(id);
    if !is_directory(inbox)? || !is_directory(&source)? {
        return Ok(None);
    }
    let installed = registry.packages.get(id);
    let (key, roots) = match installed {
        Some(entry) => (entry.publisher_key.clone(), entry.roots.clone()),
        None => (
            signed::public_key(&source.join("publisher.pub"))?,
            if id.parse::<Provider>().is_ok() {
                Vec::new()
            } else {
                read_source_folders(&source)?
            },
        ),
    };
    validate_roots(id, &roots)?;
    let (release, digest) = signed::preview(&source, &key)?;
    if release.id != id {
        return Err(AppError::configuration(
            "staged folder must match the signed connector ID",
        ));
    }
    if installed.is_some_and(|entry| entry.revision >= release.revision) {
        return Ok(None);
    }
    let effective = match id.parse::<Provider>() {
        Ok(provider) => native.get(&provider).cloned().unwrap_or_default(),
        Err(_) => roots.clone(),
    };
    let publisher_fingerprint = blake3::hash(key.as_bytes()).to_hex().to_string();
    let snapshot = serde_json::to_vec(&(
        &digest,
        &publisher_fingerprint,
        &effective,
        installed.map(|entry| (entry.revision, entry.metadata_digest.as_str())),
    ))
    .map_err(|_| AppError::configuration("could not encode staged connector review"))?;
    Ok(Some(Offer {
        view: ConnectorOffer {
            id: id.to_owned(),
            revision: release.revision,
            installed_revision: installed.map(|entry| entry.revision),
            roots: effective,
            publisher_fingerprint,
            review: blake3::hash(&snapshot).to_hex().to_string(),
        },
        source,
        key,
        roots,
        digest,
    }))
}

fn is_directory(path: &Path) -> Result<bool, AppError> {
    match fs::symlink_metadata(path) {
        Ok(metadata) if metadata.file_type().is_dir() => Ok(true),
        Ok(_) => Err(AppError::configuration(
            "the connector inbox and packages must be directories",
        )),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(false),
        Err(error) => Err(AppError::io(error)),
    }
}

fn read_source_folders(source: &Path) -> Result<Vec<PathBuf>, AppError> {
    let file = source.join("source-folders.toml");
    if !fs::symlink_metadata(&file)
        .map_err(AppError::io)?
        .file_type()
        .is_file()
    {
        return Err(AppError::configuration(
            "source-folders.toml must be a regular file",
        ));
    }
    let bytes = durable::read(&file, 32 * 1024).map_err(AppError::io)?;
    let invalid = || AppError::configuration("invalid staged connector source-folders.toml");
    let folder_file: SourceFolders =
        toml::from_str(std::str::from_utf8(&bytes).map_err(|_| invalid())?)
            .map_err(|_| invalid())?;
    Ok(folder_file.roots)
}
