//! Read a growing JSONL history from where the last read stopped (#351).
//!
//! A read keeps a [`Resume`]: the pass's [`Snapshot`] after the file's last
//! complete record, how far that is, and digests of the file's first bytes
//! and of the bytes just before it. The next read resumes from there and
//! reads only what follows, when the same build reads it, the file still
//! begins with those bytes and holds them where they were, and the last
//! whole read is less than a day old. Anything else, or any doubt, reads the
//! whole file. The result is what reading the whole file gives: the pass
//! resumes exactly where it stopped, and `parsers/fold_tests.rs` checks that.
use crate::parsers::Snapshot;
use crate::prefix;
use crate::provider::Provider;
use crate::{AppError, ParsedFile, SourceStamp};
use serde::{Deserialize, Serialize};
use std::path::Path;

/// How long a file is read from where it stopped before it is read whole.
const WHOLE_EVERY_SECONDS: i64 = 24 * 60 * 60;

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Resume {
    /// The interpretation and the build that read it.
    reader: String,
    provider: Provider,
    /// Bytes through the last complete record.
    offset: u64,
    windows: prefix::Windows,
    /// When the file was last read whole, in seconds since 1970.
    whole_at: i64,
    snapshot: Snapshot,
}

fn reader() -> String {
    format!(
        "{}:{}",
        crate::certificate::INTERPRETATION_VERSION,
        mash_model::build::revision()
    )
}

fn now() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |elapsed| {
            i64::try_from(elapsed.as_secs()).unwrap_or(i64::MAX)
        })
}

/// Read a native JSONL history as `stamp` describes it, from where
/// `previous` stopped when it can be trusted, else whole. Returns the parse
/// and what the next read may resume, and records the bytes read in `stamp`
/// so it can verify the file did not change while it was read.
pub fn parse(
    path: &Path,
    provider: Provider,
    stamp: &mut SourceStamp,
    previous: Option<Resume>,
) -> Result<(ParsedFile, Option<Resume>), AppError> {
    let previous = previous.filter(|previous| {
        previous.reader == reader()
            && previous.provider == provider
            && now().saturating_sub(previous.whole_at) < WHOLE_EVERY_SECONDS
            && previous
                .windows
                .hold(path, previous.offset)
                .unwrap_or(false)
    });
    let (start, whole_at) = previous
        .as_ref()
        .map_or((0, now()), |previous| (previous.offset, previous.whole_at));
    let capture = prefix::capture_from(path, stamp, start)?;
    stamp.prefix = Some(capture.proof.clone());
    let mut fold = match previous {
        Some(previous) => crate::parsers::Fold::resume(path, previous.snapshot)?,
        None => crate::parsers::Fold::new(path, provider),
    };
    fold.read(capture.complete)?;
    let snapshot = fold.snapshot()?;
    fold.read(capture.partial)?;
    let parsed = fold.finish()?;
    let resume = snapshot.map(|snapshot| Resume {
        reader: reader(),
        provider,
        offset: capture.boundary,
        windows: capture.windows,
        whole_at,
        snapshot,
    });
    Ok((parsed, resume))
}

/// [`crate::parse_source_with_retries`] for a native JSONL history, reading
/// from where `previous` stopped when it can be trusted.
pub fn parse_with_retries(
    source: &crate::HistorySource,
    stamp: &mut SourceStamp,
    provider: Provider,
    previous: Option<Resume>,
) -> Result<(ParsedFile, Option<Resume>), AppError> {
    let mut previous = previous;
    for attempt in 0..crate::SOURCE_ATTEMPTS {
        if attempt > 0 {
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
        *stamp = match source.stamp() {
            Ok(stamp) => stamp,
            Err(error) if error.error.kind == crate::ErrorKind::SourceChanged => continue,
            Err(error) => return Err(error),
        };
        stamp.verify(&source.identity)?;
        // A failed attempt may have consumed what it resumed; read whole.
        let result = parse(&source.identity.path, provider, stamp, previous.take());
        let result = result.and_then(|parsed| stamp.verify(&source.identity).map(|()| parsed));
        match result {
            Err(error) if error.error.kind == crate::ErrorKind::SourceChanged => {}
            result => return result,
        }
    }
    Err(AppError::source_changed())
}

/// Whether a source is read by [`parse`]: a native Claude Code or Codex JSONL
/// file, as `parse_stable_source` captures them.
pub fn applies(source: &crate::HistorySource, provider: Provider) -> bool {
    matches!(provider, Provider::ClaudeCode | Provider::Codex)
        && source.identity.session.is_none()
        && source.dependencies.is_empty()
}

impl Resume {
    pub fn offset(&self) -> u64 {
        self.offset
    }
}
