//! Resolve connector declarations inside an already installed package.

use super::Process;
use crate::AppError;
use crate::config::{ConfiguredConnector, SignedConnector};
use mash_ingest::connector;
use mash_model::platform::connector::{Mounts, Sandbox};
use serde::Deserialize;
use std::{
    collections::BTreeSet,
    ffi::OsString,
    fs,
    io::Read,
    path::{Component, Path, PathBuf},
    time::SystemTime,
};

mod catalog;
pub use catalog::{Catalog, bundled};

const MAX_MANIFEST_BYTES: u64 = 64 * 1024;
const MAX_CONNECTORS_PER_PACKAGE: usize = 32;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Package {
    protocol: u16,
    connectors: Vec<Declaration>,
    legacy_inbox: Option<InboxReader>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct InboxReader {
    executable: PathBuf,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Declaration {
    id: String,
    executable: PathBuf,
    #[serde(default)]
    arguments: Vec<String>,
}

/// A package member resolved to its installed executable. This does not
/// install a package or infer permissions to read any source roots.
#[derive(Clone, PartialEq, Eq)]
pub struct Connector {
    pub id: String,
    executable: PathBuf,
    arguments: Vec<OsString>,
    executable_revision: ExecutableRevision,
    signed: Option<(PathBuf, SignedConnector)>,
    retired_exporters: Option<BTreeSet<String>>,
    sandbox: Option<Sandbox>,
}

#[derive(Clone, PartialEq, Eq)]
struct ExecutableRevision {
    length: u64,
    modified: Option<SystemTime>,
    created: Option<SystemTime>,
}

impl Connector {
    /// Watch mount points for replacement while the connector watches their contents.
    pub fn watch_mount_points(&self, roots: &[PathBuf]) -> Vec<PathBuf> {
        self.sandbox
            .as_ref()
            .map_or_else(Vec::new, |sandbox| sandbox.watch_paths(roots))
    }

    pub(crate) async fn mounts(&self, roots: &[PathBuf]) -> Result<Mounts, AppError> {
        let Some(sandbox) = self.sandbox.clone() else {
            return Ok(Mounts::default());
        };
        let roots = roots.to_vec();
        crate::blocking(move || {
            sandbox.mounts(&roots).map_err(|error| {
                AppError::configuration(format!("could not prepare connector isolation: {error}"))
            })
        })
        .await
    }

    pub(crate) async fn start(
        &self,
        roots: Vec<PathBuf>,
        authoritative: bool,
        mounts: Mounts,
    ) -> Result<Process, AppError> {
        if let Some((path, trust)) = &self.signed {
            let (path, trust, id) = (path.clone(), trust.clone(), self.id.clone());
            crate::blocking(move || super::signed::verify_installed(&path, &id, &trust)).await?;
        }
        Process::start(
            &self.executable,
            &self.arguments,
            roots,
            authoritative,
            self.retired_exporters.clone(),
            mounts,
        )
        .await
    }

    pub(crate) fn is_legacy_inbox(&self) -> bool {
        self.retired_exporters.is_some()
    }
}

pub fn configured(id: &str, package: &Path) -> Result<Connector, AppError> {
    load(package)?
        .into_iter()
        .find(|connector| connector.id == id)
        .ok_or_else(|| AppError::configuration(format!("package does not declare connector {id}")))
}

pub fn resolve(id: &str, settings: &ConfiguredConnector) -> Result<Connector, AppError> {
    let directory = settings.package.canonicalize().map_err(AppError::io)?;
    let mut connector = if let Some(trust) = &settings.signed {
        let contents = super::signed::verified_manifest(&directory, id, trust)?;
        let mut reader = parse(&directory, &contents)?
            .into_iter()
            .find(|connector| connector.id == id)
            .ok_or_else(|| {
                AppError::configuration("signed package does not declare its connector ID")
            })?;
        reader.signed = Some((directory.clone(), trust.clone()));
        reader
    } else {
        configured(id, &directory)?
    };
    connector.sandbox = Some(Sandbox::new(directory, settings.runtime_paths.clone()));
    Ok(connector)
}

pub fn load(package: &Path) -> Result<Vec<Connector>, AppError> {
    let (directory, manifest) = read_package(package)?;
    declarations(&directory, manifest)
}

fn read_package(package: &Path) -> Result<(PathBuf, Package), AppError> {
    let package = package.canonicalize().map_err(AppError::io)?;
    let file = package
        .join("connectors.toml")
        .canonicalize()
        .map_err(AppError::io)?;
    if !file.starts_with(&package) || !file.is_file() {
        return Err(AppError::configuration(
            "connector manifest must be inside its installed package",
        ));
    }
    let mut contents = String::new();
    fs::File::open(file)
        .map_err(AppError::io)?
        .take(MAX_MANIFEST_BYTES + 1)
        .read_to_string(&mut contents)
        .map_err(AppError::io)?;
    if contents.len() as u64 > MAX_MANIFEST_BYTES {
        return Err(AppError::configuration(
            "connector manifest exceeds its size limit",
        ));
    }
    Ok((package, decode(&contents)?))
}

fn parse(package: &Path, contents: &str) -> Result<Vec<Connector>, AppError> {
    declarations(package, decode(contents)?)
}

fn decode(contents: &str) -> Result<Package, AppError> {
    let manifest: Package = toml::from_str(contents)
        .map_err(|_| AppError::configuration("invalid connector manifest"))?;
    if manifest.protocol != connector::VERSION {
        return Err(AppError::configuration(
            "connector protocol version does not match Mash",
        ));
    }
    if !(1..=MAX_CONNECTORS_PER_PACKAGE).contains(&manifest.connectors.len()) {
        return Err(AppError::configuration(
            "invalid connector count in package",
        ));
    }
    Ok(manifest)
}

fn declarations(package: &Path, manifest: Package) -> Result<Vec<Connector>, AppError> {
    let mut ids = BTreeSet::new();
    manifest
        .connectors
        .into_iter()
        .map(|connector| {
            if !mash_model::provider::valid_exporter(&connector.id)
                || !ids.insert(connector.id.clone())
            {
                return Err(AppError::configuration(
                    "connector package contains an invalid or repeated ID",
                ));
            }
            resolve_declaration(package, connector)
        })
        .collect()
}

fn resolve_declaration(package: &Path, declaration: Declaration) -> Result<Connector, AppError> {
    let (executable, metadata) = resolve_executable(package, &declaration.executable)?;
    Ok(Connector {
        signed: None,
        retired_exporters: None,
        sandbox: None,
        id: declaration.id,
        executable,
        arguments: declaration
            .arguments
            .into_iter()
            .map(OsString::from)
            .collect(),
        executable_revision: ExecutableRevision {
            length: metadata.len(),
            modified: metadata.modified().ok(),
            created: metadata.created().ok(),
        },
    })
}

fn resolve_executable(package: &Path, path: &Path) -> Result<(PathBuf, fs::Metadata), AppError> {
    if path.as_os_str().is_empty()
        || path
            .components()
            .any(|part| !matches!(part, Component::Normal(_)))
    {
        return Err(AppError::configuration(
            "connector executable must be relative to its package",
        ));
    }
    let executable = package.join(path);
    #[cfg(windows)]
    let executable = if executable.extension().is_none() {
        executable.with_extension("exe")
    } else {
        executable
    };
    let executable = executable.canonicalize().map_err(AppError::io)?;
    let metadata = executable
        .starts_with(package)
        .then(|| executable.metadata())
        .transpose()
        .map_err(AppError::io)?
        .filter(mash_model::platform::is_executable)
        .ok_or_else(|| {
            AppError::configuration("connector executable is outside its package or cannot be run")
        })?;
    Ok((executable, metadata))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bundled_readers_use_the_same_manifest_as_other_packages() {
        let package = tempfile::tempdir().unwrap();
        let (bin, root) = if cfg!(target_os = "linux") {
            ("bin", "lib/mash/connectors")
        } else if cfg!(target_os = "macos") {
            ("MacOS", "Resources/connectors")
        } else {
            ("bin", "bin/connectors")
        };
        let readers = package.path().join(root).join("agent-readers");
        fs::create_dir_all(&readers).unwrap();
        let executable = readers.join(if cfg!(windows) {
            "mash-agent-connector.exe"
        } else {
            "mash-agent-connector"
        });
        fs::copy(std::env::current_exe().unwrap(), executable).unwrap();
        let template =
            include_str!("../../../../packaging/connectors/agent-readers/connectors.toml");
        fs::write(readers.join("connectors.toml"), template).unwrap();
        let connectors = catalog::installed(&package.path().join(bin)).unwrap();
        assert_eq!(connectors.ids().count(), 6);
        for id in connectors.ids() {
            assert_eq!(
                connectors.required(id).unwrap().arguments,
                [OsString::from(id)]
            );
        }
        let legacy = connectors.inbox(BTreeSet::new()).unwrap();
        assert!(legacy.is_legacy_inbox());
        assert_eq!(legacy.arguments, [OsString::from("legacy-inbox")]);
    }

    #[test]
    fn a_bad_declaration_or_package_does_not_hide_unrelated_readers() {
        let package = tempfile::tempdir().unwrap();
        let packages = package.path().join("connectors");
        let first = packages.join("first");
        let second = packages.join("second");
        let invalid = packages.join("invalid");
        for path in [&first, &second, &invalid] {
            fs::create_dir_all(path).unwrap();
        }
        fs::copy(std::env::current_exe().unwrap(), first.join("reader.exe")).unwrap();
        fs::write(
            first.join("connectors.toml"),
            r#"protocol = 1
[[connectors]]
id = "working"
executable = "reader.exe"
[[connectors]]
id = "missing"
executable = "missing.exe"
[[connectors]]
id = "duplicate"
executable = "reader.exe"
"#,
        )
        .unwrap();
        fs::write(
            second.join("connectors.toml"),
            r#"protocol = 1
[[connectors]]
id = "duplicate"
executable = "other.exe"
"#,
        )
        .unwrap();
        fs::write(invalid.join("connectors.toml"), "not a manifest").unwrap();
        let catalog = catalog::installed(package.path()).unwrap();
        assert!(catalog.required("working").is_ok());
        assert!(catalog.required("missing").is_err());
        let Err(error) = catalog.required("duplicate") else {
            panic!("a duplicate connector was admitted");
        };
        assert!(error.error.message.contains("occurs more than once"));
    }

    #[test]
    fn manifest_cannot_name_an_executable_outside_its_package() {
        let package = tempfile::tempdir().unwrap();
        fs::write(
            package.path().join("connectors.toml"),
            r#"
protocol = 1
[[connectors]]
id = "example"
executable = "../reader"
"#,
        )
        .unwrap();
        assert!(load(package.path()).is_err());
    }
}
