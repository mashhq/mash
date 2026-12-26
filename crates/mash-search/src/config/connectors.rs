use crate::{AppError, provider::Provider};
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, HashSet},
    path::PathBuf,
};

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct ConfiguredConnector {
    pub package: PathBuf,
    pub roots: Vec<PathBuf>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub runtime_paths: Vec<PathBuf>,
    #[serde(skip)]
    pub signed: Option<SignedConnector>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SignedConnector {
    pub revision: u32,
    pub publisher_key: String,
    pub metadata_digest: String,
}

pub(super) fn validate(connectors: &BTreeMap<String, ConfiguredConnector>) -> Result<(), AppError> {
    if connectors.len() > 128 {
        return Err(AppError::configuration("too many configured connectors"));
    }
    for (id, connector) in connectors {
        if !mash_model::provider::valid_exporter(id) || id.parse::<Provider>().is_ok() {
            return Err(AppError::configuration(format!(
                "invalid custom connector ID: {id}"
            )));
        }
        if !connector.package.is_absolute() {
            return Err(AppError::configuration(format!(
                "connector {id} package must be absolute"
            )));
        }
        validate_roots(&connector.roots, &format!("connector {id}"))?;
        if !connector.runtime_paths.is_empty() {
            validate_roots(
                &connector.runtime_paths,
                &format!("connector {id} runtime paths"),
            )?;
        }
    }
    Ok(())
}

pub(super) fn validate_roots(roots: &[PathBuf], label: &str) -> Result<(), AppError> {
    if roots.is_empty() {
        return Err(AppError::configuration(format!(
            "{label} roots must not be empty"
        )));
    }
    let mut unique = HashSet::with_capacity(roots.len());
    for root in roots {
        if !root.is_absolute() {
            return Err(AppError::configuration(format!(
                "{label} root is not absolute: {}",
                root.display()
            )));
        }
        if !unique.insert(root) {
            return Err(AppError::configuration(format!(
                "{label} has duplicate root: {}",
                root.display()
            )));
        }
    }
    Ok(())
}
