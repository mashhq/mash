//! Discover packages installed beside the host executable.
use super::{AppError, Connector, Package, connector_package, resolve_declaration, resolve_reader};
use std::{
    collections::{BTreeMap, BTreeSet, btree_map::Entry},
    path::{Path, PathBuf},
};

#[derive(Default)]
pub struct Catalog {
    readers: BTreeMap<String, Result<Connector, String>>,
    inbox: Option<Result<Connector, String>>,
    unavailable: Option<String>,
}

impl Catalog {
    pub fn ids(&self) -> impl Iterator<Item = &str> {
        self.readers.keys().map(String::as_str)
    }

    pub fn required(&self, id: &str) -> Result<&Connector, AppError> {
        match self.readers.get(id) {
            Some(Ok(connector)) => Ok(connector),
            Some(Err(message)) => Err(AppError::configuration(format!(
                "history connector {id}: {message}"
            ))),
            None => Err(AppError::configuration(self.unavailable.clone().unwrap_or_else(|| {
                format!("history connector {id} is missing; reinstall Mash with its connector packages")
            }))),
        }
    }

    pub fn inbox(&self, retired_exporters: BTreeSet<String>) -> Result<Connector, AppError> {
        match &self.inbox {
            Some(Ok(reader)) => {
                let mut reader = reader.clone();
                reader.retired_exporters = Some(retired_exporters);
                Ok(reader)
            }
            Some(Err(message)) => Err(AppError::configuration(message.clone())),
            None => Err(AppError::configuration(
                self.unavailable
                    .clone()
                    .unwrap_or_else(|| "the legacy inbox reader package is missing".into()),
            )),
        }
    }

    fn add_package(&mut self, directory: &Path, package: Package) {
        for declaration in package.connectors {
            if !mash_model::provider::valid_exporter(&declaration.id) {
                tracing::warn!(package = %directory.display(), "connector package contains an invalid ID");
                continue;
            }
            match self.readers.entry(declaration.id.clone()) {
                Entry::Vacant(entry) => {
                    entry.insert(
                        resolve_declaration(directory, declaration)
                            .map_err(|error| error.error.message),
                    );
                }
                Entry::Occupied(mut entry) => {
                    let _ = entry.insert(Err(
                        "connector ID occurs more than once in the installed packages".into(),
                    ));
                }
            }
        }
        if let Some(inbox) = package.legacy_inbox {
            self.inbox = Some(if self.inbox.is_some() {
                Err("more than one legacy inbox reader is installed".into())
            } else {
                resolve_reader(
                    directory,
                    crate::provider::Provider::Custom.as_str().into(),
                    &inbox.executable,
                    vec!["legacy-inbox".into()],
                )
                .map_err(|error| error.error.message)
            });
        }
    }

    #[cfg(all(test, unix))]
    pub(crate) fn from_readers(readers: Vec<Connector>) -> Self {
        Self {
            readers: readers
                .into_iter()
                .map(|reader| (reader.id.clone(), Ok(reader)))
                .collect(),
            ..Self::default()
        }
    }
}

/// Packages installed alongside Mash are part of its verified distribution.
pub fn bundled() -> Catalog {
    match connector_package::installed().map(catalog) {
        Ok(catalog) => catalog,
        Err(error) => Catalog {
            unavailable: Some(error.error.message),
            ..Catalog::default()
        },
    }
}

#[cfg(test)]
pub(super) fn installed(bin: &Path) -> Result<Catalog, AppError> {
    connector_package::installed_at(bin).map(catalog)
}

fn catalog(packages: Vec<(PathBuf, Package)>) -> Catalog {
    let mut catalog = Catalog::default();
    for (directory, package) in packages {
        catalog.add_package(&directory, package);
    }
    catalog
}
