//! Reading an agent's settings files, and finding the programs they name.
use super::Environment;
use std::path::{Path, PathBuf};

/// Bounded reads and deliberately generic parse failures keep credentials out of diagnostics.
pub(super) fn read<T: serde::de::DeserializeOwned>(path: &Path) -> Result<Option<T>, &'static str> {
    let Some(bytes) = read_bytes(path)? else {
        return Ok(None);
    };
    parse(path, &bytes).map(Some)
}

pub(super) fn read_bytes(path: &Path) -> Result<Option<Vec<u8>>, &'static str> {
    use std::io::Read;
    let file = match std::fs::File::open(path) {
        Ok(file) => file,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(_) => return Err("Cannot read this settings file; check its permissions."),
    };
    let mut bytes = Vec::new();
    file.take(4 * 1024 * 1024 + 1)
        .read_to_end(&mut bytes)
        .map_err(|_| "Cannot read this settings file.")?;
    if bytes.len() > 4 * 1024 * 1024 {
        return Err("Settings file exceeds the 4 MiB inspection limit.");
    }
    Ok(Some(bytes))
}

pub(super) fn parse<T: serde::de::DeserializeOwned>(
    path: &Path,
    bytes: &[u8],
) -> Result<T, &'static str> {
    if path
        .extension()
        .is_some_and(|extension| extension == "toml")
    {
        let text = std::str::from_utf8(bytes).map_err(|_| "Settings file is not UTF-8.")?;
        toml::from_str(text).map_err(
            |_| "Invalid or unsupported TOML settings; inspect the file in the agent client.",
        )
    } else {
        serde_json::from_slice(bytes).map_err(
            |_| "Invalid or unsupported JSON settings; inspect the file in the agent client.",
        )
    }
}

pub(super) fn executable(command: &str, environment: &Environment) -> Option<PathBuf> {
    let path = Path::new(command);
    if path.is_absolute() || path.components().count() > 1 {
        let path = environment.cwd.join(path);
        return is_executable(&path).then_some(path);
    }
    crate::platform::find_program(command, &environment.path, &environment.cwd)
}

pub(super) fn is_executable(path: &Path) -> bool {
    path.metadata()
        .is_ok_and(|metadata| crate::platform::is_executable(&metadata))
}
