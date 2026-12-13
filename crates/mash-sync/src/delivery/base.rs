//! What the service acknowledged of a source, so its next read can send only
//! what follows (GitHub #351).
//!
//! A base is the client's guess. The service checks it against what it holds
//! and rejects a delta whose base it no longer holds; the client then sends
//! the whole source. So a base file that is missing, outdated or left behind
//! by an interruption costs one whole snapshot, never history: it is written
//! only after a commit's applied receipt is persisted and removed on any other
//! outcome, without being atomic with the queue state.
use super::Queue;
use crate::{AppError, provider::Provider};
use mash_model::platform::durable;
use mash_silver::ingestion::{Source, chain::Chain};
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

/// How many of the last acknowledged positions a delta may continue from, so
/// a read that changed the last few messages (a reply still being written)
/// still sends only them.
pub const WINDOW: usize = 16;

/// A long Claude Code session's lineage is a few megabytes.
const MAX_BYTES: usize = 256 * 1024 * 1024;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SourceBase {
    pub interpretation_version: u32,
    /// The ingestion recipe the source's stamp fingerprint begins with.
    pub recipe: String,
    /// Messages the service acknowledged.
    pub messages: u64,
    /// The chain values after the last `chain.len()` of them, oldest first.
    pub chain: Vec<String>,
    /// A Claude Code source's whole lineage as acknowledged, against which
    /// only changed entries are sent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lineage: Option<mash_silver::claude::Lineage>,
}

/// The lineage entries to send with a delta, and the digest the whole
/// lineage then has: those new or changed since `acknowledged`. `None` when
/// an acknowledged entry is gone, which only a whole lineage can say.
pub fn lineage_delta(
    acknowledged: &mash_silver::claude::Lineage,
    current: &mash_silver::claude::Lineage,
) -> Option<(mash_silver::claude::Lineage, String)> {
    if acknowledged.keys().any(|key| !current.contains_key(key)) {
        return None;
    }
    let changed = current
        .iter()
        .filter(|(key, parent)| acknowledged.get(*key) != Some(parent))
        .map(|(key, parent)| (key.clone(), parent.clone()))
        .collect();
    Some((changed, mash_silver::ingestion::chain::lineage(current)))
}

/// Sources whose reads mostly grow at the end. Other agents rewrite in place
/// often enough that a delta would rarely hold; they send whole sources.
pub fn eligible(provider: Provider) -> bool {
    matches!(
        provider,
        Provider::ClaudeCode | Provider::Codex | Provider::Custom
    )
}

impl SourceBase {
    /// Whether this base was taken under the same reading rules.
    pub fn compatible(&self, recipe: &str) -> bool {
        self.interpretation_version == mash_silver::certificate::INTERPRETATION_VERSION
            && self.recipe == recipe
    }

    /// The longest acknowledged prefix the newly read source still has:
    /// `chain[i]` is the value after `i + 1` of its messages.
    pub fn continues(&self, chain: &[Chain]) -> Option<(u64, Chain)> {
        let first = self.messages + 1 - self.chain.len() as u64;
        self.chain
            .iter()
            .enumerate()
            .rev()
            .find_map(|(index, value)| {
                let messages = first + index as u64;
                let position = usize::try_from(messages).ok()?.checked_sub(1)?;
                let current = chain.get(position)?;
                (current.hex() == *value).then_some((messages, *current))
            })
    }
}

/// The chain values of a source as it is sent, kept for its next base.
pub(super) struct Tail {
    pub(super) messages: u64,
    pub(super) chain: std::collections::VecDeque<Chain>,
    pub(super) last: Chain,
}

impl Tail {
    pub(super) fn new(messages: u64, earlier: &[Chain]) -> Self {
        let mut tail = Self {
            messages: 0,
            chain: std::collections::VecDeque::new(),
            last: Chain::start(),
        };
        for value in &earlier[earlier.len().saturating_sub(WINDOW)..] {
            tail.chain.push_back(*value);
            tail.last = *value;
        }
        tail.messages = messages;
        tail
    }

    pub(super) fn push(
        &mut self,
        message: &mash_silver::NormalizedMessage,
    ) -> Result<(), AppError> {
        self.last = self.last.push(message)?;
        self.messages += 1;
        self.chain.push_back(self.last);
        if self.chain.len() > WINDOW {
            self.chain.pop_front();
        }
        Ok(())
    }

    pub(super) fn base(
        &self,
        recipe: &str,
        lineage: Option<mash_silver::claude::Lineage>,
    ) -> Option<SourceBase> {
        (self.messages > 0).then(|| SourceBase {
            interpretation_version: mash_silver::certificate::INTERPRETATION_VERSION,
            recipe: recipe.to_owned(),
            messages: self.messages,
            chain: self.chain.iter().map(|value| value.hex()).collect(),
            lineage,
        })
    }
}

impl Queue {
    fn base_path(&self, source: &Source) -> PathBuf {
        let key = blake3::hash(super::source_key(source).as_bytes()).to_hex();
        self.directory.join(format!("base-{key}.json"))
    }

    /// The acknowledged base of a source, if this computer kept one that is
    /// still readable. An unreadable one is ignored: the source is sent whole.
    pub fn base(&self, source: &Source) -> Option<SourceBase> {
        let bytes = durable::read(&self.base_path(source), MAX_BYTES).ok()?;
        serde_json::from_slice::<SourceBase>(&bytes)
            .ok()
            .filter(|base| {
                !base.chain.is_empty()
                    && base.chain.len() <= WINDOW
                    && base.chain.len() as u64 <= base.messages
            })
    }

    pub(super) fn keep_base(
        &self,
        source: &Source,
        base: Option<&SourceBase>,
    ) -> Result<(), AppError> {
        let path = self.base_path(source);
        match base {
            Some(base) => {
                let bytes = serde_json::to_vec(base)
                    .map_err(|_| AppError::internal("could not encode a source base"))?;
                durable::replace(&path, &bytes).map_err(AppError::io)
            }
            None => match durable::remove_file(&path) {
                Err(error) if error.kind() != std::io::ErrorKind::NotFound => {
                    Err(AppError::io(error))
                }
                _ => Ok(()),
            },
        }
    }

    /// Remove every kept base, with the queue state they describe.
    pub(super) fn forget_bases(directory: &std::path::Path) -> Result<(), AppError> {
        for entry in std::fs::read_dir(directory).map_err(AppError::io)? {
            let path = entry.map_err(AppError::io)?.path();
            if path
                .file_name()
                .and_then(|name| name.to_str())
                .is_some_and(|name| {
                    name.starts_with("base-")
                        && std::path::Path::new(name)
                            .extension()
                            .is_some_and(|extension| extension.eq_ignore_ascii_case("json"))
                })
            {
                durable::remove_file(&path).map_err(AppError::io)?;
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests;
