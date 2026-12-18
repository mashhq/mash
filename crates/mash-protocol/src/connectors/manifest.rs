//! Resolve connector declarations inside an already installed package.

use super::Process;
use crate::AppError;
use mash_ingest::connector;
use serde::Deserialize;
use std::{
    collections::BTreeSet,
    ffi::OsString,
    fs,
    io::Read,
    path::{Component, Path, PathBuf},
};

const MAX_MANIFEST_BYTES: u64 = 64 * 1024;
const MAX_CONNECTORS_PER_PACKAGE: usize = 32;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Package {
    protocol: u16,
    connectors: Vec<Declaration>,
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
pub struct Connector {
    pub id: String,
    executable: PathBuf,
    arguments: Vec<OsString>,
}

impl Connector {
    pub async fn start(
        &self,
        roots: Vec<PathBuf>,
        authoritative: bool,
    ) -> Result<Process, AppError> {
        Process::start(&self.executable, &self.arguments, roots, authoritative).await
    }
}

pub fn load(package: &Path) -> Result<Vec<Connector>, AppError> {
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
    let manifest: Package = toml::from_str(&contents)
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
            let executable = resolve_executable(&package, &connector.executable)?;
            Ok(Connector {
                id: connector.id,
                executable,
                arguments: connector
                    .arguments
                    .into_iter()
                    .map(OsString::from)
                    .collect(),
            })
        })
        .collect()
}

fn resolve_executable(package: &Path, path: &Path) -> Result<PathBuf, AppError> {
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
    if !executable.starts_with(package)
        || !mash_model::platform::is_executable(&executable.metadata().map_err(AppError::io)?)
    {
        return Err(AppError::configuration(
            "connector executable is outside its package or cannot be run",
        ));
    }
    Ok(executable)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bundled_readers_use_the_same_manifest_as_other_packages() {
        let package = tempfile::tempdir().unwrap();
        let executable = package.path().join(if cfg!(windows) {
            "mash-agent-connector.exe"
        } else {
            "mash-agent-connector"
        });
        fs::copy(std::env::current_exe().unwrap(), executable).unwrap();
        let template =
            include_str!("../../../../packaging/connectors/agent-readers/connectors.toml");
        fs::write(package.path().join("connectors.toml"), template).unwrap();
        let connectors = load(package.path()).unwrap();
        assert_eq!(connectors.len(), 6);
        for connector in connectors {
            assert_eq!(connector.arguments, [OsString::from(connector.id)]);
        }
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
