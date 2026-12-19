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
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub legacy_inbox: Option<LegacyInbox>,
    #[serde(skip)]
    pub signed: Option<SignedConnector>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SignedConnector {
    pub revision: u32,
    pub publisher_key: String,
    pub metadata_digest: String,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct LegacyInbox {
    pub root: PathBuf,
    #[serde(default)]
    pub format: InboxFormat,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub formats: BTreeMap<String, InboxFormat>,
}

#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum InboxFormat {
    #[default]
    Snapshot,
    AppendLog,
}

impl LegacyInbox {
    pub fn format_for(&self, chat: &str) -> InboxFormat {
        self.formats.get(chat).copied().unwrap_or(self.format)
    }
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
        if let Some(inbox) = &connector.legacy_inbox {
            if !inbox.root.is_absolute() {
                return Err(AppError::configuration(format!(
                    "connector {id} legacy inbox root must be absolute"
                )));
            }
            if inbox.formats.len() > 10_000
                || inbox.formats.keys().any(|id| {
                    id.trim().is_empty() || id.len() > 256 || id.chars().any(char::is_control)
                })
            {
                return Err(AppError::configuration(format!(
                    "connector {id} has invalid legacy inbox chat IDs"
                )));
            }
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
