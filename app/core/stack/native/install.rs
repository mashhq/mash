//! Downloading and unpacking a pinned program: one bounded attempt, the
//! archive's size and SHA-256 checked before anything is unpacked, and the
//! unpacked copy moved into place only when it is whole. A failure leaves
//! nothing behind.
use super::super::selection::Platform;
use super::release::{Asset, Program};
use crate::AppError;
use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};

/// Staging directories under `programs`; one left by a stopped run is removed.
const STAGING_PREFIX: &str = ".download-";
/// No pinned archive unpacks to more than this, or to more entries.
const MAX_UNPACKED_BYTES: u64 = 1024 * 1024 * 1024;
const MAX_ENTRIES: usize = 50_000;

/// A pinned program and where its archive comes from.
#[derive(Debug, Clone)]
pub(super) struct Source {
    pub(super) program: Program,
    /// The release's download directory, without a trailing slash.
    pub(super) base: String,
    pub(super) asset: Asset,
}

impl Source {
    /// The publisher's release of `program` for `platform`.
    pub(super) fn of(program: Program, platform: Platform) -> Option<Self> {
        Some(Self {
            program,
            base: program.base(),
            asset: program.asset(platform)?,
        })
    }

    /// The publishers' releases of what the service runs, for `platform`.
    pub(super) fn pinned(platform: Platform) -> Option<Vec<Self>> {
        Program::SERVICE
            .into_iter()
            .map(|program| Self::of(program, platform))
            .collect()
    }

    /// Where the program lives once installed.
    pub(super) fn directory(&self, programs: &Path) -> PathBuf {
        programs.join(self.program.directory())
    }

    /// Whether an unpacked copy with every file the service runs is there.
    /// A copy is moved into place whole, so a present one was verified.
    pub(super) fn installed(&self, programs: &Path) -> bool {
        let directory = self.directory(programs);
        self.program.executables().iter().all(|executable| {
            std::fs::metadata(directory.join(executable))
                .is_ok_and(|metadata| crate::platform::is_executable(&metadata))
        })
    }

    fn url(&self) -> String {
        format!("{}/{}", self.base, self.asset.name)
    }

    /// Download, verify and unpack the program into `programs`. `received`
    /// is told the bytes downloaded so far.
    pub(super) async fn install(
        &self,
        programs: &Path,
        received: &mut (dyn FnMut(u64) + Send),
    ) -> Result<(), AppError> {
        let staging = tempfile::Builder::new()
            .prefix(STAGING_PREFIX)
            .tempdir_in(programs)
            .map_err(AppError::io)?;
        let archive = staging.path().join(self.asset.name);
        self.download(&archive, received).await?;
        let unpacked = staging.path().join("unpacked");
        let target = self.directory(programs);
        let title = self.program.title();
        let executables = self.program.executables();
        crate::blocking(move || {
            unpack(&archive, &unpacked, title)?;
            let root = root(&unpacked)?;
            if let Some(missing) = executables
                .iter()
                .find(|executable| !root.join(executable).is_file())
            {
                return Err(AppError::shared(format!(
                    "The {title} archive holds no {missing}; nothing was installed."
                )));
            }
            if target.exists() {
                // A copy without all its files, from a run that was stopped.
                std::fs::remove_dir_all(&target).map_err(AppError::io)?;
            }
            std::fs::rename(&root, &target).map_err(AppError::io)?;
            if let Some(parent) = target.parent() {
                crate::platform::sync_directory(parent).map_err(AppError::io)?;
            }
            Ok(())
        })
        .await
    }

    async fn download(
        &self,
        path: &Path,
        received: &mut (dyn FnMut(u64) + Send),
    ) -> Result<(), AppError> {
        use tokio::io::AsyncWriteExt;
        let url = self.url();
        let title = self.program.title();
        let unreachable = |error: &dyn std::fmt::Display| {
            AppError::shared(format!(
                "Could not download {title} from {url}: {error}. Check that this computer reaches GitHub, then run the command again. Nothing was installed."
            ))
        };
        let client = reqwest::Client::builder()
            .connect_timeout(std::time::Duration::from_secs(15))
            .read_timeout(std::time::Duration::from_secs(60))
            .user_agent(concat!("mash/", env!("CARGO_PKG_VERSION")))
            .build()
            .map_err(|error| AppError::internal(format!("HTTP client: {error}")))?;
        let mut response = client
            .get(&url)
            .send()
            .await
            .map_err(|error| unreachable(&error))?;
        if !response.status().is_success() {
            return Err(unreachable(&format!("HTTP {}", response.status())));
        }
        let expected = self.asset.size;
        if let Some(length) = response.content_length()
            && length != expected
        {
            return Err(self.mismatch(&format!("{length} bytes instead of {expected}")));
        }
        let mut file = tokio::fs::File::create(path).await.map_err(AppError::io)?;
        let mut hash = Sha256::new();
        let mut total = 0_u64;
        while let Some(chunk) = response
            .chunk()
            .await
            .map_err(|error| unreachable(&error))?
        {
            total += chunk.len() as u64;
            if total > expected {
                return Err(self.mismatch(&format!("more than {expected} bytes")));
            }
            hash.update(&chunk);
            file.write_all(&chunk).await.map_err(AppError::io)?;
            received(total);
        }
        if total != expected {
            return Err(unreachable(&format!(
                "the download ended after {total} of {expected} bytes"
            )));
        }
        file.sync_all().await.map_err(AppError::io)?;
        let actual = hex::encode(hash.finalize());
        if actual != self.asset.sha256 {
            return Err(self.mismatch(&format!(
                "SHA-256 {actual} instead of the pinned {}",
                self.asset.sha256
            )));
        }
        Ok(())
    }

    fn mismatch(&self, detail: &str) -> AppError {
        AppError::shared(format!(
            "The downloaded {} is not the pinned {} ({detail}). It was discarded and nothing was installed. Run the command again later, and report it if this persists.",
            self.asset.name,
            self.program.title()
        ))
    }
}

/// Unpack a verified `.tar.gz` into the new directory `target`, refusing
/// entries that would land outside it and an archive larger than any pinned
/// one could be.
fn unpack(archive: &Path, target: &Path, title: &str) -> Result<(), AppError> {
    let corrupt = |error: &dyn std::fmt::Display| {
        AppError::shared(format!(
            "Could not unpack the {title} archive ({error}); nothing was installed."
        ))
    };
    let mut builder = std::fs::DirBuilder::new();
    crate::platform::private_directory(&mut builder);
    builder.create(target).map_err(AppError::io)?;
    let file = std::fs::File::open(archive).map_err(AppError::io)?;
    let mut entries = tar::Archive::new(flate2::read::GzDecoder::new(file));
    entries.set_preserve_permissions(true);
    let (mut bytes, mut count) = (0_u64, 0_usize);
    for entry in entries.entries().map_err(|error| corrupt(&error))? {
        let mut entry = entry.map_err(|error| corrupt(&error))?;
        count += 1;
        bytes = bytes.saturating_add(entry.size());
        if count > MAX_ENTRIES || bytes > MAX_UNPACKED_BYTES {
            return Err(corrupt(&"it is implausibly large"));
        }
        if !entry.unpack_in(target).map_err(|error| corrupt(&error))? {
            return Err(corrupt(&"an entry names a place outside the archive"));
        }
    }
    if count == 0 {
        return Err(corrupt(&"it is empty"));
    }
    Ok(())
}

/// The program's own directory in what was unpacked: the archive's single
/// top-level directory when it has one, else everything unpacked.
fn root(unpacked: &Path) -> Result<PathBuf, AppError> {
    let mut entries = std::fs::read_dir(unpacked)
        .map_err(AppError::io)?
        .collect::<Result<Vec<_>, _>>()
        .map_err(AppError::io)?;
    match (entries.pop(), entries.is_empty()) {
        (Some(only), true) if only.path().is_dir() => Ok(only.path()),
        _ => Ok(unpacked.to_path_buf()),
    }
}

/// The Python that the pinned `uv` installs for the Insights runtime.
pub(super) const PYTHON: &str = "python";

/// Remove what a newer `mash` no longer uses, once the service has started
/// with the pinned programs: earlier versions and stopped downloads. What
/// the Insights runtime was installed with stays until that is upgraded.
pub(super) fn remove_others(programs: &Path) {
    let mut current: Vec<String> = Program::SERVICE
        .into_iter()
        .map(Program::directory)
        .collect();
    current.push(PYTHON.to_owned());
    for entry in std::fs::read_dir(programs).into_iter().flatten().flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        if name.starts_with("uv-") {
            current.push(name);
        }
    }
    for entry in std::fs::read_dir(programs).into_iter().flatten().flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        if !current.contains(&name) {
            let _ = std::fs::remove_dir_all(entry.path());
        }
    }
}

/// Remove downloads a stopped run left half done.
pub(super) fn remove_staging(programs: &Path) {
    for entry in std::fs::read_dir(programs).into_iter().flatten().flatten() {
        if entry
            .file_name()
            .to_string_lossy()
            .starts_with(STAGING_PREFIX)
        {
            let _ = std::fs::remove_dir_all(entry.path());
        }
    }
}
