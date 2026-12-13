//! What a source's last read leaves for its next (GitHub #351): where the
//! parse of its file stopped, and each message's digest as it was sent.
//!
//! Both are caches of this computer's own reading, not of what the service
//! holds: a missing, unreadable or outdated one only makes the next read do
//! all the work again. They are kept beside the upload queue.
use super::Queue;
use crate::AppError;
use mash_model::platform::durable;
use mash_silver::{
    NormalizedMessage,
    ingestion::{Source, chain::Chain},
    resume::Resume,
};
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

/// A parse holds every message read so far; a long agent session's is a few
/// hundred megabytes at most.
const MAX_RESUME_BYTES: usize = 1024 * 1024 * 1024;
const MAX_PREPARED_BYTES: usize = 256 * 1024 * 1024;

/// Each message's digest as it was last sent, by position, with the digest
/// of the message as it was read.
#[derive(Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Prepared {
    /// The rules it was prepared under: ingestion recipe, masking rules and
    /// build.
    key: String,
    digests: Vec<(String, String)>,
}

impl Prepared {
    fn key(recipe: &str) -> String {
        format!(
            "{recipe}{}:{}",
            mash_model::redaction::rules(),
            mash_model::build::revision()
        )
    }

    /// The digest a message read as `message` was sent with before, if it is
    /// at the same position and was read the same.
    pub(super) fn sent(&self, position: usize, message: &NormalizedMessage) -> Option<String> {
        let (read, sent) = self.digests.get(position)?;
        // Attachments are read from their files, which may have changed.
        (message.attachments.is_empty() && *read == read_digest(message).ok()?)
            .then(|| sent.clone())
    }
}

pub(super) fn read_digest(message: &NormalizedMessage) -> Result<String, AppError> {
    Chain::message_digest(message)
}

impl Queue {
    fn cache_path(&self, kind: &str, source: &Source) -> PathBuf {
        let key = blake3::hash(super::source_key(source).as_bytes()).to_hex();
        self.directory.join(format!("{kind}-{key}.json"))
    }

    /// Where this source's last parse stopped.
    pub(super) fn resume(&self, source: &Source) -> Option<Resume> {
        let bytes = durable::read(&self.cache_path("parse", source), MAX_RESUME_BYTES).ok()?;
        serde_json::from_slice(&bytes).ok()
    }

    pub(super) fn keep_resume(
        &self,
        source: &Source,
        resume: Option<&Resume>,
    ) -> Result<(), AppError> {
        keep(&self.cache_path("parse", source), resume)
    }

    pub(super) fn prepared(&self, source: &Source, recipe: &str) -> Prepared {
        durable::read(&self.cache_path("prepared", source), MAX_PREPARED_BYTES)
            .ok()
            .and_then(|bytes| serde_json::from_slice::<Prepared>(&bytes).ok())
            .filter(|prepared| prepared.key == Prepared::key(recipe))
            .unwrap_or_default()
    }

    pub(super) fn keep_prepared(
        &self,
        source: &Source,
        recipe: &str,
        digests: Vec<(String, String)>,
    ) -> Result<(), AppError> {
        let prepared = Prepared {
            key: Prepared::key(recipe),
            digests,
        };
        keep(&self.cache_path("prepared", source), Some(&prepared))
    }
}

fn keep(path: &std::path::Path, value: Option<&impl Serialize>) -> Result<(), AppError> {
    match value {
        Some(value) => {
            let bytes = serde_json::to_vec(value)
                .map_err(|_| AppError::internal("could not encode a reading cache"))?;
            durable::replace(path, &bytes).map_err(AppError::io)
        }
        None => match durable::remove_file(path) {
            Err(error) if error.kind() != std::io::ErrorKind::NotFound => Err(AppError::io(error)),
            _ => Ok(()),
        },
    }
}
