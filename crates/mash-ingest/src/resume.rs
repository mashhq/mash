//! Read a growing JSONL history from where the last read stopped (#351).
//!
//! A read keeps, in two files the caller names ([`Kept`]), where its pass
//! stopped: after the file's last complete record. A small manifest holds the
//! pass's [`State`], how far that is, and a digest of every byte through that
//! position; an append-only log holds the messages,
//! Claude keys and ancestry the pass gathered, which only grow. The next read
//! hashes the retained prefix and parses only what follows, when the same build
//! reads it, every retained byte still matches, and the last whole read is
//! less than a day old; it then appends
//! what it gathered to the log and rewrites the manifest. Anything else, or
//! any doubt, reads the whole file and writes both anew. The result is what
//! reading the whole file gives: `parsers/fold_tests.rs` checks that.
use crate::parsers::{Fold, Increment, State};
use crate::prefix;
use crate::provider::Provider;
use crate::{AppError, ParsedFile, SourceStamp};
use mash_model::platform::durable;
use serde::{Deserialize, Serialize};
use std::io::BufReader;
use std::path::{Path, PathBuf};

mod log;

/// How long a file is read from where it stopped before it is read whole.
const WHOLE_EVERY_SECONDS: i64 = 24 * 60 * 60;
/// A log may hold ancestry entries it replaced as many again as it holds
/// live ones, plus this margin, before it is written anew.
const LOG_SLACK: usize = 4096;
const MAX_MANIFEST_BYTES: usize = 64 * 1024 * 1024;
const MAX_LOG_BYTES: u64 = 1024 * 1024 * 1024;

/// Where a source's kept pass lives.
#[derive(Clone, Debug)]
pub struct Kept {
    pub manifest: PathBuf,
    pub log: PathBuf,
}

/// Where a pass stopped in its history.
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Position {
    /// The interpretation and the build that read it.
    reader: String,
    provider: Provider,
    /// Bytes of the history through the last complete record.
    offset: u64,
    digest: String,
    /// When the history was last read whole, in seconds since 1970.
    whole_at: i64,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Manifest {
    position: Position,
    state: State,
    /// Bytes of the log that hold the pass; anything past them was written
    /// by a read that did not finish and is dropped.
    log_bytes: u64,
    /// Ancestry entries in the log, and those the pass holds.
    logged_ancestry: usize,
    ancestry: usize,
}

/// The agent's interpretation and the build that read it.
fn reader(provider: Provider, build: &str) -> String {
    format!(
        "framed-v1:{}:{}",
        crate::certificate::interpretation_version(provider),
        build
    )
}

fn now() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |elapsed| {
            i64::try_from(elapsed.as_secs()).unwrap_or(i64::MAX)
        })
}

impl Kept {
    /// Read a bounded cache of this build. Capture verifies its source digest.
    fn manifest(&self, provider: Provider, reader: &str) -> Option<Manifest> {
        let bytes = mash_model::platform::durable::read(&self.manifest, MAX_MANIFEST_BYTES).ok()?;
        let manifest: Manifest = serde_json::from_slice(&bytes).ok()?;
        let position = &manifest.position;
        let trusted = position.reader == reader
            && position.provider == provider
            && now().saturating_sub(position.whole_at) < WHOLE_EVERY_SECONDS;
        trusted.then_some(manifest)
    }

    /// Keep `increment`: appended to the log when `append` says how many of
    /// its bytes and ancestry entries hold the earlier pass, else as a new
    /// log. Returns the bytes written.
    fn save(
        &self,
        position: Position,
        increment: Increment,
        append: Option<(u64, usize)>,
    ) -> Result<u64, AppError> {
        let entries = log::encode(&increment.logged)?;
        let (log_bytes, logged_ancestry) = if let Some((kept, logged)) = append {
            // Only what a finished read kept is extended; a torn tail goes.
            durable::append(&self.log, kept, &entries).map_err(AppError::io)?;
            (
                kept + entries.len() as u64,
                logged + increment.logged_ancestry,
            )
        } else {
            // No manifest may describe part of a log being written anew.
            durable::remove_file(&self.manifest).map_err(AppError::io)?;
            durable::replace(&self.log, &entries).map_err(AppError::io)?;
            (entries.len() as u64, increment.logged_ancestry)
        };
        let manifest = Manifest {
            position,
            state: increment.state,
            log_bytes,
            logged_ancestry,
            ancestry: increment.ancestry,
        };
        let bytes = serde_json::to_vec(&manifest)
            .map_err(|_| AppError::internal("could not encode a kept parse"))?;
        mash_model::platform::durable::replace(&self.manifest, &bytes).map_err(AppError::io)?;
        Ok(entries.len() as u64 + bytes.len() as u64)
    }

    /// Forget the kept pass: the manifest first, which makes the log unused.
    fn remove(&self) {
        for path in [&self.manifest, &self.log] {
            let _ = mash_model::platform::durable::remove_file(path);
        }
    }
}

/// What one read did, for measurement.
#[derive(Clone, Copy, Debug, Default)]
pub struct Read {
    /// Whether it resumed a kept pass.
    pub resumed: bool,
    /// Bytes it wrote to keep its pass.
    pub kept_bytes: u64,
}

/// Read a native JSONL history as `stamp` describes it, from where the pass
/// in `kept` stopped when it can be trusted, else whole, and keep the pass
/// for the next read. Records the bytes read in `stamp` so it can verify the
/// file did not change while it was read.
pub fn parse(
    path: &Path,
    provider: Provider,
    stamp: &mut SourceStamp,
    kept: &Kept,
) -> Result<(ParsedFile, Read), AppError> {
    if provider == Provider::Custom {
        return crate::inbox::resume::parse(path, stamp, kept, mash_model::build::revision());
    }
    parse_native(path, provider, stamp, kept, mash_model::build::revision())
}

fn parse_native(
    path: &Path,
    provider: Provider,
    stamp: &mut SourceStamp,
    kept: &Kept,
    build: &str,
) -> Result<(ParsedFile, Read), AppError> {
    let reader = reader(provider, build);
    let manifest = kept.manifest(provider, &reader);
    let previous = manifest
        .as_ref()
        .map(|manifest| (manifest.position.offset, manifest.position.digest.as_str()));
    let mut capture = prefix::capture_from(path, stamp, previous)?;
    let loaded = manifest.filter(|_| capture.resumed).and_then(|manifest| {
        let bytes = durable::prefix(&kept.log, manifest.log_bytes, MAX_LOG_BYTES).ok()?;
        let entries = log::Entries {
            reader: BufReader::new(bytes),
            remaining: manifest.log_bytes,
        };
        let fold = Fold::resume(path, manifest.state, entries).ok()?;
        Some((
            fold,
            (manifest.log_bytes, manifest.logged_ancestry),
            manifest.position.whole_at,
        ))
    });
    if capture.resumed && loaded.is_none() {
        capture = prefix::capture_from(path, stamp, None)?;
    }
    stamp.prefix = Some(capture.proof.clone());
    let (mut fold, mut append, whole_at) = match loaded {
        Some((fold, log, whole_at)) => (fold, Some(log), whole_at),
        None => (Fold::new(path, provider), None, now()),
    };
    let mut read = Read {
        resumed: append.is_some(),
        kept_bytes: 0,
    };
    fold.read(capture.complete)?;
    // The pass is kept before its end is read, even when that end fails: a
    // replay still being written stays resumable.
    let increment = match fold.increment(append.is_none())? {
        // A log that holds more replaced ancestry than live is written anew.
        Some(increment)
            if append.is_some_and(|(_, logged)| {
                logged + increment.logged_ancestry > 2 * increment.ancestry + LOG_SLACK
            }) =>
        {
            append = None;
            fold.increment(true)?
        }
        increment => increment,
    };
    match increment {
        Some(increment) => {
            let position = Position {
                reader,
                provider,
                offset: capture.boundary,
                digest: capture.digest,
                whole_at,
            };
            read.kept_bytes = kept.save(position, increment, append)?;
        }
        None => kept.remove(),
    }
    fold.read(capture.partial)?;
    Ok((fold.finish()?, read))
}

/// [`crate::parse_source_with_retries`] for a native JSONL history, reading
/// from where the pass in `kept` stopped when it can be trusted.
pub fn parse_with_retries(
    source: &crate::HistorySource,
    stamp: &mut SourceStamp,
    provider: Provider,
    kept: &Kept,
) -> Result<ParsedFile, AppError> {
    parse_with_retries_for_build(source, stamp, provider, kept, mash_model::build::revision())
}

/// Read under the packaged reader program's build identity. The caller owns
/// the cache lock for the lifetime of the read.
#[tracing::instrument(name = "parse_source", skip_all, fields(attempts = tracing::field::Empty))]
pub fn parse_with_retries_for_build(
    source: &crate::HistorySource,
    stamp: &mut SourceStamp,
    provider: Provider,
    kept: &Kept,
    build: &str,
) -> Result<ParsedFile, AppError> {
    retry(source, stamp, |path, stamp| {
        if provider == Provider::Custom {
            return crate::inbox::resume::parse(path, stamp, kept, build).map(|(parsed, _)| parsed);
        }
        parse_native(path, provider, stamp, kept, build).map(|(parsed, _)| parsed)
    })
}

pub(crate) fn retry(
    source: &crate::HistorySource,
    stamp: &mut SourceStamp,
    mut read: impl FnMut(&Path, &mut SourceStamp) -> Result<ParsedFile, AppError>,
) -> Result<ParsedFile, AppError> {
    for attempt in 0..crate::SOURCE_ATTEMPTS {
        tracing::Span::current().record("attempts", attempt + 1);
        if attempt > 0 {
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
        *stamp = match source.stamp() {
            Ok(stamp) => stamp,
            Err(error) if error.error.kind == crate::ErrorKind::SourceChanged => continue,
            Err(error) => return Err(error),
        };
        let result = stamp
            .verify(&source.identity)
            .and_then(|()| read(&source.identity.path, stamp))
            .and_then(|parsed| stamp.verify(&source.identity).map(|()| parsed));
        match result {
            Err(error) if error.error.kind == crate::ErrorKind::SourceChanged => {}
            result => return result,
        }
    }
    Err(AppError::source_changed())
}

/// Whether a source is read by [`parse`]: its provider's class
/// admits it (the native file families, custom JSONL), as
/// `parse_stable_source` captures them.
pub fn applies(source: &crate::HistorySource, provider: Provider) -> bool {
    (match provider {
        // The two JSONL families resume; the store families and the
        // Python-read providers do not. The inbox resumes its JSONL
        // exports only.
        Provider::ClaudeCode | Provider::Codex => true,
        Provider::Custom => source
            .identity
            .path
            .extension()
            .is_some_and(|value| value == "jsonl"),
        Provider::Opencode
        | Provider::Copilot
        | Provider::Cursor
        | Provider::Grok
        | Provider::Antigravity => false,
    })
        && source.identity.session.is_none()
        && source.dependencies.is_empty()
}
