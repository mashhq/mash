//! What the service acknowledged of a source, so its next read can send only
//! what follows (GitHub #351).
//!
//! A base is the client's guess. The service checks it against what it holds
//! and rejects a delta whose base it no longer holds; the client then sends
//! the whole source. It is kept in the transaction that records a commit's
//! applied receipt and removed in the one that records any other outcome.
use super::{Queue, store};
use crate::{AppError, provider::Provider};
use mash_ingest::ingestion::{Source, chain::Chain};
use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};

/// How many of the last acknowledged positions a delta may continue from, so
/// a read that changed the last few messages (a reply still being written)
/// still sends only them.
pub const WINDOW: usize = 16;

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
    pub lineage: Option<mash_ingest::claude::Lineage>,
}

/// The lineage entries to send with a delta, and the digest the whole
/// lineage then has: those new or changed since `acknowledged`. `None` when
/// an acknowledged entry is gone, which only a whole lineage can say.
pub fn lineage_delta(
    acknowledged: &mash_ingest::claude::Lineage,
    current: &mash_ingest::claude::Lineage,
) -> Option<(mash_ingest::claude::Lineage, String)> {
    if acknowledged.keys().any(|key| !current.contains_key(key)) {
        return None;
    }
    let changed = current
        .iter()
        .filter(|(key, parent)| acknowledged.get(*key) != Some(parent))
        .map(|(key, parent)| (key.clone(), parent.clone()))
        .collect();
    Some((changed, mash_ingest::ingestion::chain::lineage(current)))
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
    /// Whether this base of a `provider` source was taken under the same
    /// reading rules.
    pub fn compatible(&self, provider: Provider, recipe: &str) -> bool {
        self.interpretation_version == mash_ingest::certificate::interpretation_version(provider)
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
        message: &mash_ingest::NormalizedMessage,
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
        provider: Provider,
        recipe: &str,
        lineage: Option<mash_ingest::claude::Lineage>,
    ) -> Option<SourceBase> {
        (self.messages > 0).then(|| SourceBase {
            interpretation_version: mash_ingest::certificate::interpretation_version(provider),
            recipe: recipe.to_owned(),
            messages: self.messages,
            chain: self.chain.iter().map(|value| value.hex()).collect(),
            lineage,
        })
    }
}

impl Queue {
    /// The acknowledged base of a source, if this computer kept one that is
    /// still readable. An unreadable one is ignored: the source is sent whole.
    pub fn base(&self, source: &Source) -> Option<SourceBase> {
        let text: String = self
            .connection
            .query_row(
                "SELECT base FROM bases WHERE source = ?1",
                [super::source_key(source)],
                |row| row.get(0),
            )
            .optional()
            .ok()??;
        serde_json::from_str::<SourceBase>(&text)
            .ok()
            .filter(|base| {
                !base.chain.is_empty()
                    && base.chain.len() <= WINDOW
                    && base.chain.len() as u64 <= base.messages
            })
    }

    #[cfg(test)]
    pub(super) fn forget_base(&self, source: &Source) {
        keep(&self.connection, source, None).unwrap();
    }
}

/// Keep `base` as the source's, or forget it, inside the caller's transaction.
pub(super) fn keep(
    connection: &Connection,
    source: &Source,
    base: Option<&SourceBase>,
) -> Result<(), AppError> {
    let key = super::source_key(source);
    match base {
        Some(base) => connection.execute(
            "INSERT OR REPLACE INTO bases VALUES (?1, ?2)",
            params![key, store::json(base)?],
        ),
        None => connection.execute("DELETE FROM bases WHERE source = ?1", [key]),
    }
    .map_err(AppError::database)?;
    Ok(())
}

#[cfg(test)]
mod tests;
