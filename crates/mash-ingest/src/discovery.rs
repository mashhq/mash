//! Discover histories, apply age horizons, and verify authoritative scans.
use super::source::Dependency;
use super::{HistorySource, SourceIdentity};
use crate::AppError;
#[cfg(any(test, feature = "test-support"))]
use crate::provider::Provider;
use std::path::Path;
#[cfg(any(test, feature = "test-support"))]
use std::path::PathBuf;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

mod session;
pub use session::Reach;

pub struct Discovery {
    pub sources: Vec<HistorySource>,
    pub complete: bool,
}

/// A session's own content summary inside a store shared with other sessions.
/// The files' size and modification time change whenever any session is
/// written, so they cannot say that this one is unchanged.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SessionContent {
    pub bytes: i64,
    pub token: String,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SourceStamp {
    pub size_bytes: i64,
    pub modified_ns: i64,
    pub fingerprint: String,
    pub activity_ns: Option<i64>,
    dependencies: Vec<Dependency>,
    pub prefix: Option<super::prefix::Prefix>,
    pub content: Option<SessionContent>,
}

impl SourceStamp {
    /// The size and fingerprint a checkpoint stores and is matched against.
    /// `verify` still compares the files themselves, so a store that changes
    /// while a session is being read is noticed either way.
    pub fn checkpoint(&self) -> (i64, &str) {
        match &self.content {
            Some(content) => (content.bytes, &content.token),
            None => (self.size_bytes, &self.fingerprint),
        }
    }

    pub fn file(size_bytes: i64, modified_ns: i64) -> Self {
        Self {
            size_bytes,
            modified_ns,
            fingerprint: String::new(),
            activity_ns: None,
            dependencies: Vec::new(),
            prefix: None,
            content: None,
        }
    }

    pub fn verify(&self, source: &SourceIdentity) -> Result<(), AppError> {
        if let Some(prefix) = &self.prefix {
            return prefix.verify(&source.path);
        }
        let mut current = source_stamp_for(source)?;
        current.include_dependencies(&self.dependencies)?;
        if current.size_bytes != self.size_bytes
            || current.modified_ns != self.modified_ns
            || current.fingerprint != self.fingerprint
        {
            return Err(AppError::source_changed());
        }
        Ok(())
    }

    pub fn include_dependencies(&mut self, paths: &[Dependency]) -> Result<(), AppError> {
        if paths.is_empty() {
            return Ok(());
        }
        let mut hash = blake3::Hasher::new();
        hash.update(self.fingerprint.as_bytes());
        for dependency in paths {
            let path = dependency.path();
            let name = path.as_os_str().as_encoded_bytes();
            hash.update(&(name.len() as u64).to_le_bytes());
            hash.update(name);
            // Optional ownership markers must invalidate the source when they
            // appear or disappear, including between parsing and publication.
            if matches!(dependency, Dependency::Optional(_)) {
                let exists = path.try_exists().map_err(AppError::io)?;
                hash.update(b"optional-dependency");
                hash.update(&[u8::from(exists)]);
                if !exists {
                    continue;
                }
            }
            let stamp = source_stamp(path)?;
            hash.update(&stamp.size_bytes.to_le_bytes());
            hash.update(&stamp.modified_ns.to_le_bytes());
            self.size_bytes = self.size_bytes.saturating_add(stamp.size_bytes);
            self.modified_ns = self.modified_ns.max(stamp.modified_ns);
        }
        self.fingerprint = hash.finalize().to_hex().to_string();
        self.dependencies = paths.to_vec();
        Ok(())
    }
}

pub fn source_stamp(path: &Path) -> Result<SourceStamp, AppError> {
    let metadata = path.metadata().map_err(|error| {
        if error.kind() == std::io::ErrorKind::NotFound {
            AppError::source_changed()
        } else {
            AppError::io(error)
        }
    })?;
    let size_bytes = i64::try_from(metadata.len())
        .map_err(|_| AppError::internal("source file is too large"))?;
    let modified_ns = metadata
        .modified()
        .map_err(AppError::io)?
        .duration_since(UNIX_EPOCH)
        .map_err(|_| AppError::internal("source modification time predates Unix epoch"))?
        .as_nanos();
    let modified_ns = i64::try_from(modified_ns)
        .map_err(|_| AppError::internal("source modification time is out of range"))?;
    Ok(SourceStamp::file(size_bytes, modified_ns))
}

pub fn source_stamp_for(source: &SourceIdentity) -> Result<SourceStamp, AppError> {
    let main = source_stamp(&source.path)?;
    if source.session.is_none() {
        return Ok(main);
    }
    let mut wal_path = source.path.as_os_str().to_os_string();
    wal_path.push("-wal");
    let wal = if Path::new(&wal_path).try_exists().map_err(AppError::io)? {
        Some(source_stamp(Path::new(&wal_path))?)
    } else {
        None
    };
    let mut hash = blake3::Hasher::new();
    for stamp in [Some(&main), wal.as_ref()] {
        hash.update(&[u8::from(stamp.is_some())]);
        if let Some(stamp) = stamp {
            hash.update(&stamp.size_bytes.to_le_bytes());
            hash.update(&stamp.modified_ns.to_le_bytes());
        }
    }
    Ok(SourceStamp {
        size_bytes: main
            .size_bytes
            .saturating_add(wal.as_ref().map_or(0, |s| s.size_bytes)),
        modified_ns: main
            .modified_ns
            .max(wal.as_ref().map_or(0, |s| s.modified_ns)),
        fingerprint: hash.finalize().to_hex().to_string(),
        activity_ns: None,
        dependencies: Vec::new(),
        prefix: None,
        content: None,
    })
}

pub fn source_layout(
    sources: &[HistorySource],
) -> std::collections::BTreeMap<String, Vec<Dependency>> {
    sources
        .iter()
        .map(|s| (s.identity.key(), s.dependencies.clone()))
        .collect()
}

pub fn cutoff_modified_ns(
    run_started: SystemTime,
    since_days: Option<u32>,
) -> Result<Option<i64>, AppError> {
    let Some(days) = since_days else {
        return Ok(None);
    };
    let seconds = u64::from(days)
        .checked_mul(24 * 60 * 60)
        .ok_or_else(|| AppError::usage("--since-days is out of range"))?;
    let cutoff = run_started
        .checked_sub(Duration::from_secs(seconds))
        .unwrap_or(UNIX_EPOCH);
    let nanoseconds = cutoff
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    let nanoseconds = i64::try_from(nanoseconds)
        .map_err(|_| AppError::internal("index cutoff is out of range"))?;
    Ok(Some(nanoseconds))
}

/// Parse one source as indexing would, for tests. Only the families
/// whose parsers live in this crate can be served: the inbox and the
/// two JSONL parsers the prefix machinery shares.
#[cfg(any(test, feature = "test-support"))]
pub fn parse_test_source(provider: Provider, source: &HistorySource) -> super::ParsedFile {
    let mut stamp = source.stamp().expect("test source stamp");
    let parser = match provider {
        Provider::Custom => super::Parser::Inbox,
        Provider::ClaudeCode => {
            super::Parser::Custom(|source| crate::parsers::parse_claude(&source.identity.path))
        }
        Provider::Codex => {
            super::Parser::Custom(|source| crate::parsers::parse_codex(&source.identity.path))
        }
        _ => panic!("provider {provider} is read by the Python connectors, not in-process"),
    };
    super::parse_stable_source(source, &mut stamp, parser).expect("test parse")
}

/// Test-only stand-in for the removed registry discovery: walk the roots
/// and collect the JSONL files the in-process parsers read, attaching the
/// Claude subagent metadata dependency exactly as the registry's decorate
/// step did. Store-backed providers are not discovered here; their tests
/// stage stores for the Python connectors instead.
#[cfg(any(test, feature = "test-support"))]
pub fn discover_history_files(
    provider: Provider,
    roots: &[PathBuf],
    authoritative: bool,
) -> Result<Discovery, AppError> {
    if provider == Provider::Custom {
        return super::inbox::discover(roots, authoritative);
    }
    let mut complete = true;
    let mut paths = std::collections::BTreeSet::new();
    for root in roots {
        if root.is_file() {
            paths.insert(root.clone());
            continue;
        }
        if !root.exists() {
            complete = false;
            continue;
        }
        for entry in walkdir::WalkDir::new(root) {
            match entry {
                Ok(entry) if entry.file_type().is_file() => {
                    paths.insert(entry.path().to_path_buf());
                }
                Ok(_) => {}
                Err(_) => complete = false,
            }
        }
    }
    let mut sources = Vec::new();
    for path in paths {
        let accepted = match provider {
            Provider::ClaudeCode => is_jsonl_path(&path),
            Provider::Codex => {
                is_jsonl_path(&path)
                    || path
                        .file_name()
                        .is_some_and(|name| name == "thread_history_1.sqlite")
            }
            _ => is_jsonl_path(&path),
        };
        if !accepted {
            continue;
        }
        let mut source = HistorySource::file(&path);
        if provider == Provider::ClaudeCode
            && let Some(meta) = crate::subagent::claude_meta_candidate(&path)
        {
            source.dependencies.push(Dependency::Optional(meta));
        }
        sources.push(source);
    }
    let _ = authoritative;
    Ok(Discovery {
        sources,
        complete,
    })
}

#[cfg(any(test, feature = "test-support"))]
fn is_jsonl_path(path: &Path) -> bool {
    path.extension()
        .and_then(|extension| extension.to_str())
        .is_some_and(|extension| extension.eq_ignore_ascii_case("jsonl"))
}
