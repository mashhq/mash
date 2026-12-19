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

const MAX_MANIFEST_BYTES: u64 = 64 * 1024;
const MAX_CONNECTORS_PER_PACKAGE: usize = 32;
const MAX_PACKAGES: usize = 128;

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

/// Packages shipped beside the Mash executable are part of its verified
/// install. A separate package installer can load its own verified roots.
pub fn bundled() -> Result<Vec<Connector>, AppError> {
    let exe = std::env::current_exe().map_err(AppError::io)?;
    let bin = exe
        .parent()
        .ok_or_else(|| AppError::configuration("Mash executable has no directory"))?;
    installed(bin)
}

pub fn legacy_inbox(retired_exporters: BTreeSet<String>) -> Result<Connector, AppError> {
    let exe = std::env::current_exe().map_err(AppError::io)?;
    let bin = exe
        .parent()
        .ok_or_else(|| AppError::configuration("Mash executable has no directory"))?;
    installed_inbox(bin, retired_exporters)
}

fn installed_inbox(bin: &Path, retired_exporters: BTreeSet<String>) -> Result<Connector, AppError> {
    let Some(directory) = installed_directory(bin)? else {
        return Err(AppError::configuration(
            "the legacy inbox reader package is missing",
        ));
    };
    let mut reader = None;
    for (number, package) in directory.enumerate() {
        if number == MAX_PACKAGES {
            return Err(AppError::configuration("too many connector packages"));
        }
        let package = package.map_err(AppError::io)?;
        if !package.file_type().map_err(AppError::io)?.is_dir() {
            continue;
        }
        let (directory, manifest) = read_package(&package.path())?;
        if let Some(inbox) = manifest.legacy_inbox {
            if reader.is_some() {
                return Err(AppError::configuration(
                    "more than one legacy inbox reader is installed",
                ));
            }
            reader = Some(resolve_declaration(
                &directory,
                Declaration {
                    id: crate::provider::Provider::Custom.as_str().into(),
                    executable: inbox.executable,
                    arguments: vec!["legacy-inbox".into()],
                },
            )?);
        }
    }
    let mut reader = reader
        .ok_or_else(|| AppError::configuration("the legacy inbox reader package is missing"))?;
    reader.retired_exporters = Some(retired_exporters);
    Ok(reader)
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
    if id.parse::<crate::provider::Provider>().is_err() {
        connector.sandbox = Some(Sandbox::new(directory, settings.runtime_paths.clone()));
    }
    Ok(connector)
}

pub fn required<'a>(connectors: &'a [Connector], id: &str) -> Result<&'a Connector, AppError> {
    connectors
        .iter()
        .find(|connector| connector.id == id)
        .ok_or_else(|| {
            AppError::configuration(format!(
                "history connector {id} is missing; reinstall Mash with its connector packages"
            ))
        })
}

fn installed(bin: &Path) -> Result<Vec<Connector>, AppError> {
    installed_directory(bin)?.map_or_else(|| Ok(Vec::new()), packages)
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

fn packages(directory: fs::ReadDir) -> Result<Vec<Connector>, AppError> {
    let mut ids = BTreeSet::new();
    let mut connectors = Vec::new();
    for (number, package) in directory.enumerate() {
        if number == MAX_PACKAGES {
            return Err(AppError::configuration("too many connector packages"));
        }
        let package = package.map_err(AppError::io)?;
        if package.file_type().map_err(AppError::io)?.is_dir() {
            for connector in load(&package.path())? {
                if !ids.insert(connector.id.clone()) {
                    return Err(AppError::configuration(
                        "connector ID occurs in multiple packages",
                    ));
                }
                connectors.push(connector);
            }
        }
    }
    Ok(connectors)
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
        let connectors = installed(&package.path().join(bin)).unwrap();
        assert_eq!(connectors.len(), 6);
        for connector in connectors {
            assert_eq!(connector.arguments, [OsString::from(connector.id)]);
        }
        let legacy = installed_inbox(&package.path().join(bin), BTreeSet::new()).unwrap();
        assert!(legacy.is_legacy_inbox());
        assert_eq!(legacy.arguments, [OsString::from("legacy-inbox")]);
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
