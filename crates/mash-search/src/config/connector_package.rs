//! On-disk package format shared by setup and connector launch.
use crate::AppError;
use mash_model::platform::connector::PROTOCOL_VERSION;
use serde::Deserialize;
use std::{
    fs,
    io::Read,
    path::{Component, Path, PathBuf},
};

mod locations;
pub(super) use locations::detect;

const MAX_MANIFEST_BYTES: u64 = 64 * 1024;
const MAX_PACKAGES: usize = 128;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Package {
    protocol: u16,
    #[serde(default)]
    pub connectors: Vec<Declaration>,
    pub legacy_inbox: Option<InboxReader>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct InboxReader {
    pub executable: PathBuf,
    #[serde(default)]
    pub arguments: Vec<String>,
    #[serde(default)]
    history_roots: Vec<locations::Root>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Declaration {
    pub id: String,
    pub executable: PathBuf,
    #[serde(default)]
    pub arguments: Vec<String>,
    #[serde(default)]
    history_roots: Vec<locations::Root>,
}

pub fn decode(contents: &str) -> Result<Package, AppError> {
    let manifest: Package = toml::from_str(contents)
        .map_err(|_| AppError::configuration("invalid connector manifest"))?;
    if manifest.protocol != PROTOCOL_VERSION {
        return Err(AppError::configuration(
            "connector protocol version does not match Mash",
        ));
    }
    if manifest.connectors.len() > 32
        || (manifest.connectors.is_empty() && manifest.legacy_inbox.is_none())
    {
        return Err(AppError::configuration(
            "invalid connector count in package",
        ));
    }
    for roots in manifest
        .connectors
        .iter()
        .map(|member| &member.history_roots)
        .chain(
            manifest
                .legacy_inbox
                .iter()
                .map(|inbox| &inbox.history_roots),
        )
    {
        if roots.len() > 32 || roots.iter().any(|root| !root.valid()) {
            return Err(AppError::configuration("invalid connector history root"));
        }
    }
    Ok(manifest)
}

pub fn read(package: &Path) -> Result<(PathBuf, Package), AppError> {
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

pub fn installed() -> Result<Vec<(PathBuf, Package)>, AppError> {
    let executable = std::env::current_exe().map_err(AppError::io)?;
    let bin = executable
        .parent()
        .ok_or_else(|| AppError::configuration("Mash executable has no directory"))?;
    installed_at(bin)
}

pub fn installed_at(bin: &Path) -> Result<Vec<(PathBuf, Package)>, AppError> {
    let Some(directory) = installed_directory(bin)? else {
        return Ok(Vec::new());
    };
    let mut packages = Vec::new();
    for (number, package) in directory.enumerate() {
        if number == MAX_PACKAGES {
            return Err(AppError::configuration("too many connector packages"));
        }
        let entry = package.and_then(|entry| Ok((entry.file_type()?, entry.path())));
        match entry {
            Ok((kind, path)) if kind.is_dir() => match read(&path) {
                Ok(package) => packages.push(package),
                Err(error) => {
                    tracing::warn!(package = %path.display(), reason = %error.error.message, "cannot read installed connector package");
                }
            },
            Ok(_) => {}
            Err(error) => tracing::warn!(%error, "cannot inspect installed connector package"),
        }
    }
    Ok(packages)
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
    // Cargo places per-unit test executables under PROFILE/build/PACKAGE/FINGERPRINT/out.
    let build = bin.ancestors().nth(3)?;
    if bin.ends_with("out") && build.ends_with("build") {
        build.parent()
    } else {
        None
    }
}

pub fn resolve_executable(
    package: &Path,
    path: &Path,
) -> Result<(PathBuf, fs::Metadata), AppError> {
    if !relative(path) {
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

fn relative(path: &Path) -> bool {
    !path.as_os_str().is_empty()
        && path
            .components()
            .all(|part| matches!(part, Component::Normal(_)))
}
