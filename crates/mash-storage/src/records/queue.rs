//! The records that need the person: the "Needs you" queue. Reading it
//! changes nothing; each item names why the person should look.
use super::Record;
use rmcp::schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// The most items one answer carries.
pub const LIMIT: usize = 50;

#[derive(Debug, Clone, Default, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(rename = "RecordQueueRequest")]
pub struct Request {
    /// Answer with `total` and `queue_revision` only, and no items.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub count_only: bool,
}

/// Why a record is in the queue. An answer's enum cannot gain a value while
/// older clients read it, so every reason the queue will ever give is here:
/// `unasked_90_days` is given only while the usage log covers the 90 days.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
#[schemars(rename = "RecordQueueReason")]
pub enum Reason {
    /// Two current, established records in one scope linked as contradicting.
    Conflict,
    /// Two established records in force, of one kind and project and on any
    /// machines, about the same subject but not saying the same: they may
    /// say different things. Nobody linked them.
    MayConflict,
    /// A current candidate: an agent's reading the person has not confirmed.
    Unconfirmed,
    /// A current record whose cited message changed or is gone.
    SourceChanged,
    /// Established and current, but no agent asked for it in 90 days and the
    /// person has not confirmed it since.
    #[serde(rename = "unasked_90_days")]
    Unasked90Days,
}

impl Reason {
    pub const fn name(self) -> &'static str {
        match self {
            Self::Conflict => "conflict",
            Self::MayConflict => "may_conflict",
            Self::Unconfirmed => "unconfirmed",
            Self::SourceChanged => "source_changed",
            Self::Unasked90Days => "unasked_90_days",
        }
    }
}

/// One queued record at its current revision, with what the stored record
/// does not say about itself.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[schemars(rename = "RecordQueueEntry")]
pub struct Entry {
    pub record: Record,
    /// The agent whose chat first supports the record.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub agent: Option<crate::provider::Provider>,
    /// Since when the statement holds (Unix ms): its effective time, else its
    /// earliest cited message.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub valid_from: Option<i64>,
    /// The reviews the service takes of this record for this item without a
    /// citation, as the dashboard makes them. `keep` is among them only when
    /// the record already cites the person's own message; an agent that
    /// cites the person's reply may keep any candidate.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub actions: Vec<super::review::Action>,
}

/// One thing to settle: a record, or the two records of a conflict.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[schemars(rename = "RecordQueueItem")]
pub struct Item {
    pub reason: Reason,
    pub records: Vec<Entry>,
    /// Since when it has needed the person (Unix ms): when the records were
    /// linked, when the later of a pair that may conflict was saved, or when
    /// the record's current revision was saved.
    pub since: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[schemars(rename = "RecordQueue")]
pub struct Response {
    /// At most [`LIMIT`] items: conflicts, then pairs that may conflict,
    /// then unconfirmed, then changed sources, then records not asked for;
    /// newest first within each.
    pub items: Vec<Item>,
    /// How many items the queue holds, including any beyond `items`.
    pub total: usize,
    /// More may exist than the bounded scan read; `total` counts what it read.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub scan_limited: bool,
    /// Names the queue's exact contents: it changes when an item joins or
    /// leaves or a queued record gains a revision.
    pub queue_revision: String,
}
