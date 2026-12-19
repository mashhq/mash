//! Verify a portable package against a Minisign public key chosen by the operator.
use crate::AppError;
use mash_model::{platform::durable, provider::valid_exporter};
use minisign_verify::{PublicKey, Signature};
use serde::Deserialize;
use std::{
    collections::{BTreeMap, BTreeSet},
    fs::{File, OpenOptions},
    io::{Read, Write},
    path::{Path, PathBuf},
};

const RELEASE: &str = "package.toml";
const SIGNATURE: &str = "package.toml.minisig";
const MAX_FILE_COUNT: usize = 2048;
const MAX_PACKAGE_BYTES: u64 = 512 * 1024 * 1024;
const MAX_METADATA: usize = 512 * 1024;
const MAX_SIGNATURE: usize = 4096;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Release {
    pub(super) id: String,
    pub(super) revision: u32,
    files: BTreeMap<String, Member>,
}

pub(super) fn verified_manifest(
    directory: &Path,
    id: &str,
    trust: &crate::config::SignedConnector,
) -> Result<String, AppError> {
    let release = verify_release(directory, id, trust)?;
    let member = &release.files["connectors.toml"];
    let bytes = read_regular(&directory.join("connectors.toml"), 64 * 1024)?;
    if bytes.len() as u64 != member.bytes || blake3::hash(&bytes).to_hex().as_str() != member.blake3
    {
        return Err(invalid(
            "connector manifest does not match the signed metadata",
        ));
    }
    String::from_utf8(bytes).map_err(|_| invalid("invalid connector manifest"))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Member {
    blake3: String,
    bytes: u64,
    #[serde(default)]
    executable: bool,
}

pub(super) fn public_key(path: &Path) -> Result<String, AppError> {
    let bytes = read_regular(path, MAX_SIGNATURE)?;
    let text = std::str::from_utf8(&bytes).map_err(|_| invalid("invalid publisher key"))?;
    let key = text.lines().nth(1).map_or(text.trim(), str::trim);
    PublicKey::from_base64(key).map_err(|_| invalid("invalid publisher key"))?;
    Ok(key.to_owned())
}

pub(super) fn metadata(source: &Path, key: &str) -> Result<Release, AppError> {
    let (release, _, _) = read_release(source, key)?;
    Ok(release)
}

pub(super) fn preview(source: &Path, key: &str) -> Result<(Release, String), AppError> {
    let (release, metadata, _) = read_release(source, key)?;
    Ok((release, blake3::hash(&metadata).to_hex().to_string()))
}

pub(super) fn stage(
    source: &Path,
    target: &Path,
    key: &str,
) -> Result<(Release, String), AppError> {
    let source = source.canonicalize().map_err(AppError::io)?;
    let (release, metadata, signature) = read_release(&source, key)?;
    copy_members(&source, target, &release.files)?;
    durable::replace(&target.join(RELEASE), &metadata).map_err(AppError::io)?;
    durable::replace(&target.join(SIGNATURE), &signature).map_err(AppError::io)?;
    Ok((release, blake3::hash(&metadata).to_hex().to_string()))
}

fn read_release(source: &Path, key: &str) -> Result<(Release, Vec<u8>, Vec<u8>), AppError> {
    let metadata = read_regular(&source.join(RELEASE), MAX_METADATA)?;
    let signature = read_regular(&source.join(SIGNATURE), MAX_SIGNATURE)?;
    let parsed = std::str::from_utf8(&signature)
        .ok()
        .and_then(|text| Signature::decode(text).ok())
        .ok_or_else(|| invalid("invalid package signature"))?;
    let key = PublicKey::from_base64(key).map_err(|_| invalid("invalid publisher key"))?;
    key.verify(&metadata, &parsed, false)
        .map_err(|_| invalid("package signature did not verify with the publisher key"))?;
    let text = std::str::from_utf8(&metadata).map_err(|_| invalid("invalid package metadata"))?;
    let release: Release = toml::from_str(text).map_err(|_| invalid("invalid package metadata"))?;
    if !valid_exporter(&release.id)
        || release.revision == 0
        || !release.files.contains_key("connectors.toml")
        || release.files.len() > MAX_FILE_COUNT
    {
        return Err(invalid("invalid package ID, revision or file list"));
    }
    let size = release
        .files
        .values()
        .try_fold(0_u64, |total, member| total.checked_add(member.bytes));
    if size.is_none_or(|size| size > MAX_PACKAGE_BYTES) {
        return Err(invalid("connector package exceeds its byte limit"));
    }
    Ok((release, metadata, signature))
}

fn read_regular(path: &Path, limit: usize) -> Result<Vec<u8>, AppError> {
    if !std::fs::symlink_metadata(path)
        .map_err(AppError::io)?
        .file_type()
        .is_file()
    {
        return Err(invalid("connector metadata and keys must be regular files"));
    }
    durable::read(path, limit).map_err(AppError::io)
}

fn relative_path(name: &str) -> Result<PathBuf, AppError> {
    if name.len() > 512 || name.split('/').count() > 16 {
        return Err(invalid("package file path exceeds its limit"));
    }
    let mut path = PathBuf::new();
    for part in name.split('/') {
        let stem = part
            .split('.')
            .next()
            .unwrap_or_default()
            .to_ascii_uppercase();
        let reserved = matches!(stem.as_str(), "CON" | "PRN" | "AUX" | "NUL")
            || (stem.starts_with("COM") || stem.starts_with("LPT"))
                && stem.len() == 4
                && stem.as_bytes()[3].is_ascii_digit();
        if part.is_empty()
            || part.starts_with('.')
            || part.ends_with('.')
            || reserved
            || !part
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.'))
        {
            return Err(invalid("package contains a nonportable file path"));
        }
        path.push(part);
    }
    if matches!(name, RELEASE | SIGNATURE) {
        return Err(invalid(
            "package metadata cannot list itself as a payload file",
        ));
    }
    Ok(path)
}

fn copy_members(
    source: &Path,
    target: &Path,
    members: &BTreeMap<String, Member>,
) -> Result<(), AppError> {
    let mut buffer = vec![0_u8; 64 * 1024];
    let mut directories = BTreeSet::new();
    for (name, member) in members {
        let path = relative_path(name)?;
        let origin = source.join(&path).canonicalize().map_err(AppError::io)?;
        if !origin.starts_with(source) || !origin.is_file() {
            return Err(invalid(
                "package payload must be a regular file inside its source directory",
            ));
        }
        let destination = target.join(path);
        let parent = destination
            .parent()
            .ok_or_else(|| invalid("invalid package path"))?;
        durable::directory(parent).map_err(AppError::io)?;
        let mut output = OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&destination)
            .map_err(AppError::io)?;
        let input = File::open(origin).map_err(AppError::io)?;
        copy_verified(input, &mut output, member, &mut buffer)?;
        set_permissions(&output, member.executable)?;
        output.sync_all().map_err(AppError::io)?;
        directories.extend(
            parent
                .ancestors()
                .take_while(|path| path.starts_with(target))
                .map(Path::to_owned),
        );
    }
    for path in directories.into_iter().rev() {
        mash_model::platform::sync_directory(&path).map_err(AppError::io)?;
    }
    Ok(())
}

fn copy_verified(
    input: File,
    output: &mut impl Write,
    member: &Member,
    buffer: &mut [u8],
) -> Result<(), AppError> {
    let expected =
        blake3::Hash::from_hex(&member.blake3).map_err(|_| invalid("invalid file digest"))?;
    let mut input = input.take(member.bytes + 1);
    let mut digest = blake3::Hasher::new();
    let mut copied = 0;
    loop {
        let read = input.read(buffer).map_err(AppError::io)?;
        if read == 0 {
            break;
        }
        copied += read as u64;
        digest.update(&buffer[..read]);
        output.write_all(&buffer[..read]).map_err(AppError::io)?;
    }
    if copied != member.bytes || digest.finalize() != expected {
        return Err(invalid("package file does not match the signed metadata"));
    }
    Ok(())
}

#[cfg(unix)]
fn set_permissions(file: &File, executable: bool) -> Result<(), AppError> {
    use std::os::unix::fs::PermissionsExt;
    file.set_permissions(std::fs::Permissions::from_mode(if executable {
        0o700
    } else {
        0o600
    }))
    .map_err(AppError::io)
}

#[cfg(not(unix))]
fn set_permissions(_file: &File, _executable: bool) -> Result<(), AppError> {
    Ok(())
}

fn invalid(message: &str) -> AppError {
    AppError::configuration(message)
}

pub(super) fn verify_installed(
    directory: &Path,
    id: &str,
    trust: &crate::config::SignedConnector,
) -> Result<(), AppError> {
    let mut members = verify_release(directory, id, trust)?.files;
    let mut buffer = vec![0_u8; 64 * 1024];
    let mut dirs = vec![(PathBuf::new(), directory.to_owned())];
    let mut visited = 0;
    while let Some((prefix, path)) = dirs.pop() {
        for entry in std::fs::read_dir(path).map_err(AppError::io)? {
            visited += 1;
            if visited > MAX_FILE_COUNT * 16 {
                return Err(invalid("installed connector contains too many entries"));
            }
            let entry = entry.map_err(AppError::io)?;
            let name = prefix.join(entry.file_name());
            let kind = entry.file_type().map_err(AppError::io)?;
            if kind.is_dir() {
                dirs.push((name, entry.path()));
                continue;
            }
            if !kind.is_file() {
                return Err(invalid("installed connector contains a non-regular file"));
            }
            if name == Path::new(RELEASE) || name == Path::new(SIGNATURE) {
                continue;
            }
            let name = name
                .components()
                .map(|part| {
                    part.as_os_str()
                        .to_str()
                        .filter(|part| !part.contains(['\\', '/']))
                })
                .collect::<Option<Vec<_>>>()
                .ok_or_else(|| invalid("invalid installed connector path"))?
                .join("/");
            let member = members
                .remove(&name)
                .ok_or_else(|| invalid("installed connector contains an unsigned file"))?;
            let input = File::open(entry.path()).map_err(AppError::io)?;
            copy_verified(input, &mut std::io::sink(), &member, &mut buffer)?;
        }
    }
    if !members.is_empty() {
        return Err(invalid("installed connector is missing a signed file"));
    }
    Ok(())
}

fn verify_release(
    directory: &Path,
    id: &str,
    trust: &crate::config::SignedConnector,
) -> Result<Release, AppError> {
    let (release, bytes, _) = read_release(directory, &trust.publisher_key)?;
    if release.id != id
        || release.revision != trust.revision
        || blake3::hash(&bytes).to_hex().as_str() != trust.metadata_digest
    {
        return Err(invalid(
            "installed connector does not match its registry entry",
        ));
    }
    Ok(release)
}
