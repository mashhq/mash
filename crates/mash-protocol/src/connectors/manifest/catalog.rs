//! Discover packages installed beside the host executable.
use super::{AppError, Connector, Declaration, Package, read_package, resolve_declaration};
use std::{
    collections::{BTreeMap, BTreeSet, btree_map::Entry},
    fs,
    path::{Path, PathBuf},
};

const MAX_PACKAGES: usize = 128;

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
                resolve_declaration(
                    directory,
                    Declaration {
                        id: crate::provider::Provider::Custom.as_str().into(),
                        executable: inbox.executable,
                        arguments: vec!["legacy-inbox".into()],
                    },
                )
                .map_err(|error| error.error.message)
            });
        }
    }

    #[cfg(test)]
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
    match std::env::current_exe()
        .map_err(AppError::io)
        .and_then(|exe| {
            installed(
                exe.parent()
                    .ok_or_else(|| AppError::configuration("Mash executable has no directory"))?,
            )
        }) {
        Ok(catalog) => catalog,
        Err(error) => Catalog {
            unavailable: Some(error.error.message),
            ..Catalog::default()
        },
    }
}

pub(super) fn installed(bin: &Path) -> Result<Catalog, AppError> {
    let mut catalog = Catalog::default();
    let Some(directory) = installed_directory(bin)? else {
        return Ok(catalog);
    };
    for (number, package) in directory.enumerate() {
        if number == MAX_PACKAGES {
            return Err(AppError::configuration("too many connector packages"));
        }
        match package_directory(package) {
            Ok(Some(path)) => match read_package(&path) {
                Ok((directory, package)) => catalog.add_package(&directory, package),
                Err(error) => {
                    tracing::warn!(package = %path.display(), reason = %error.error.message, "cannot read installed connector package");
                }
            },
            Ok(None) => {}
            Err(error) => tracing::warn!(%error, "cannot inspect installed connector package"),
        }
    }
    Ok(catalog)
}

fn package_directory(entry: std::io::Result<fs::DirEntry>) -> std::io::Result<Option<PathBuf>> {
    let entry = entry?;
    Ok(entry.file_type()?.is_dir().then(|| entry.path()))
}

fn installed_directory(bin: &Path) -> Result<Option<fs::ReadDir>, AppError> {
    let mut roots = vec![bin.join("connectors")];
    #[cfg(any(test, feature = "test-support"))]
    if let Some(profile) = test_profile(bin) {
        roots.push(profile.join("connectors"));
    }
    if let Some(prefix) = bin.parent() {
        if cfg!(target_os = "linux") && bin.ends_with("bin") {
            roots.push(prefix.join("lib/mash/connectors"));
            // Tauri uses the desktop product name for its AppImage resources.
            roots.push(prefix.join("lib/Mash/connectors"));
        }
        if cfg!(target_os = "macos") && bin.ends_with("MacOS") {
            roots.push(prefix.join("Resources/connectors"));
        }
    }
    for root in roots {
        match fs::read_dir(root) {
            Ok(directory) => return Ok(Some(directory)),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(error) => return Err(AppError::io(error)),
        }
    }
    Ok(None)
}

#[cfg(any(test, feature = "test-support"))]
fn test_profile(bin: &Path) -> Option<&Path> {
    if bin.ends_with("deps") {
        return bin.parent();
    }
    // Cargo's per-unit build directory places the test executable under
    // PROFILE/build/PACKAGE/FINGERPRINT/out.
    let build = bin.ancestors().nth(3)?;
    if bin.ends_with("out") && build.ends_with("build") {
        build.parent()
    } else {
        None
    }
}
