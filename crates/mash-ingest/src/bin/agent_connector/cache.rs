//! Private, disposable parse state for the packaged native reader.
use mash_ingest::{
    HistorySource, ParsedFile, SourceStamp,
    resume::{self, Kept},
};
use mash_model::{AppError, file_lock::FileLock, platform::durable, provider::Provider};
use std::{
    fs,
    path::{Path, PathBuf},
};

pub(super) struct Cache {
    directory: PathBuf,
    build: String,
    _writer: FileLock,
}

impl Cache {
    pub(super) fn supported(provider: Provider) -> bool {
        // The parse cache serves the one family this binary still
        // reads; the Python connectors keep their own state.
        provider == Provider::Custom
    }

    pub(super) fn open(root: &Path, provider: Provider) -> Option<Self> {
        if !root.is_absolute() || !Self::supported(provider) {
            return None;
        }
        managed_directory(root)?;
        let directory = root.join(provider.as_str());
        managed_directory(&directory)?;
        // The worker can outlive a host killed during a read. Let the next
        // worker index without the cache until the old writer has exited.
        let writer = durable::lock(&directory.join("writer.lock")).ok()??;
        let mut digest = blake3::Hasher::new();
        digest
            .update_reader(fs::File::open(std::env::current_exe().ok()?).ok()?)
            .ok()?;
        Some(Self {
            directory,
            build: digest.finalize().to_hex().to_string(),
            _writer: writer,
        })
    }

    pub(super) fn parse(
        &self,
        key: &str,
        history: &HistorySource,
        stamp: &mut SourceStamp,
        provider: Provider,
    ) -> Result<ParsedFile, AppError> {
        let key = blake3::hash(key.as_bytes()).to_hex();
        let kept = Kept {
            manifest: self.directory.join(format!("parse-{key}.json")),
            log: self.directory.join(format!("parse-log-{key}.bin")),
        };
        resume::parse_with_retries_for_build(history, stamp, provider, &kept, &self.build)
    }
}

fn managed_directory(path: &Path) -> Option<()> {
    durable::directory(path).ok()?;
    let kind = path.symlink_metadata().ok()?.file_type();
    kind.is_dir().then_some(())
}
