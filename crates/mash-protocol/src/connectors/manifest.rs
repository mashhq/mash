//! Resolve connector declarations inside an already installed package.

use super::Process;
use crate::AppError;
use crate::config::{
    ConfiguredConnector, SignedConnector,
    connector_package::{self, Declaration, Package},
};
use mash_model::platform::connector::{Mounts, Sandbox};
use std::{
    collections::BTreeSet,
    ffi::OsString,
    path::{Path, PathBuf},
    time::SystemTime,
};

mod catalog;
pub use catalog::{Catalog, bundled};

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
    connector.sandbox = Some(Sandbox::new(id, directory, settings.runtime_paths.clone()));
    Ok(connector)
}

pub fn load(package: &Path) -> Result<Vec<Connector>, AppError> {
    let (directory, manifest) = connector_package::read(package)?;
    declarations(&directory, manifest)
}

fn parse(package: &Path, contents: &str) -> Result<Vec<Connector>, AppError> {
    declarations(package, connector_package::decode(contents)?)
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
    resolve_reader(
        package,
        declaration.id,
        &declaration.executable,
        declaration.arguments,
    )
}

fn resolve_reader(
    package: &Path,
    id: String,
    path: &Path,
    arguments: Vec<String>,
) -> Result<Connector, AppError> {
    let (executable, metadata) = connector_package::resolve_executable(package, path)?;
    Ok(Connector {
        signed: None,
        retired_exporters: None,
        sandbox: None,
        id,
        executable,
        arguments: arguments.into_iter().map(OsString::from).collect(),
        executable_revision: ExecutableRevision {
            length: metadata.len(),
            modified: metadata.modified().ok(),
            created: metadata.created().ok(),
        },
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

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
        let python_executable = readers.join(if cfg!(windows) {
            "mash-agent-connector-py.exe"
        } else {
            "mash-agent-connector-py"
        });
        fs::copy(std::env::current_exe().unwrap(), python_executable).unwrap();
        let template =
            include_str!("../../../../packaging/connectors/agent-readers/connectors.toml");
        fs::write(readers.join("connectors.toml"), template).unwrap();
        let connectors = catalog::installed(&package.path().join(bin)).unwrap();
        assert_eq!(connectors.ids().count(), 7);
        // The agent connectors run the Python readers; the argument is
        // the connector's registered Python name, which differs from
        // the manifest id where the Rust reader used another word.
        let python_names = [
            ("antigravity", "antigravity"),
            ("claude-code", "claude"),
            ("codex", "codex"),
            ("copilot", "copilot"),
            ("cursor", "grok"),
            ("grok", "grok-build"),
            ("opencode", "opencode"),
        ];
        for (id, python_name) in python_names {
            let connector = connectors.required(id).unwrap();
            assert_eq!(connector.arguments, [OsString::from(python_name)]);
            assert!(
                connector
                    .executable
                    .file_name()
                    .unwrap()
                    .to_string_lossy()
                    .starts_with("mash-agent-connector-py"),
                "connector {id} must run the Python readers"
            );
        }
        let legacy = connectors.inbox(BTreeSet::new()).unwrap();
        assert!(legacy.is_legacy_inbox());
        assert_eq!(legacy.arguments, [OsString::from("legacy-inbox")]);
    }

    #[test]
    fn an_inbox_package_supplies_its_own_launch_arguments_and_needs_no_other_reader() {
        let package = tempfile::tempdir().unwrap();
        let inbox = package.path().join("connectors/inbox");
        fs::create_dir_all(&inbox).unwrap();
        fs::copy(std::env::current_exe().unwrap(), inbox.join("reader.exe")).unwrap();
        fs::write(
            inbox.join("connectors.toml"),
            r#"protocol = 1
[legacy_inbox]
executable = "reader.exe"
arguments = ["--migrate", "one argument"]
"#,
        )
        .unwrap();
        let catalog = catalog::installed(package.path()).unwrap();
        assert_eq!(catalog.ids().count(), 0);
        let reader = catalog
            .inbox(BTreeSet::from(["old-exporter".into()]))
            .unwrap();
        assert_eq!(
            reader.arguments,
            [OsString::from("--migrate"), OsString::from("one argument")]
        );
        assert_eq!(
            reader.retired_exporters,
            Some(BTreeSet::from(["old-exporter".into()]))
        );
        assert_eq!(reader.id, crate::provider::Provider::Custom.as_str());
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
