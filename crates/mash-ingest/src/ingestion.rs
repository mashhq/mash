//! Bounded client delivery commands. The service owns canonical reconciliation.
//!
//! Identity comes from authentication. A client instance and sequence identify
//! each immutable command. The service persists its receipt in the same
//! transaction as the command, including commands that only stage a source.
use serde::{Deserialize, Serialize};

use crate::{NormalizedMessage, enrichment, provider::Provider, subagent::Subagent};

pub mod chain;
mod validation;

/// Maximum encoded command size, including metadata and JSON escaping.
pub const MAX_COMMAND_BYTES: usize = 64 * 1024 * 1024;
pub const MAX_CHUNK_MESSAGES: usize = 4096;
pub const MAX_CHUNK_LINEAGE: usize = 1024;
/// Bounds staging for a single source without requiring it in one request.
pub const MAX_SOURCE_BYTES: u64 = 2 * 1024 * 1024 * 1024;
pub const MAX_SOURCE_MESSAGES: u64 = 2_000_000;
pub const VERSION: u32 = 1;
/// Unchanged sources one `ObserveSources` command names, at most.
pub const MAX_OBSERVATIONS: usize = 1024;
/// Bound the work admitted to one grouped ingestion transaction.
pub const MAX_UPLOAD_BATCH: usize = 32;
pub const MAX_UPLOAD_BATCH_BYTES: usize = 32 * 1024 * 1024;

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct UploadBatch {
    pub uploads: Vec<Upload>,
}

impl UploadBatch {
    pub fn validate(&self) -> Result<(), crate::AppError> {
        let uploads = &self.uploads;
        if uploads.is_empty() || uploads.len() > MAX_UPLOAD_BATCH {
            return Err(crate::AppError::usage("invalid ingestion batch size"));
        }
        for pair in uploads.windows(2) {
            let [first, next] = pair else {
                continue;
            };
            if first.instance != next.instance
                || first.sequence.checked_add(1) != Some(next.sequence)
            {
                return Err(crate::AppError::usage("ingestion batch must be contiguous"));
            }
        }
        Ok(())
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Upload {
    pub version: u32,
    /// Opaque client installation identity. Changing it requires server admission.
    pub instance: String,
    /// Starts at one and advances only after a matching receipt.
    pub sequence: u64,
    /// BLAKE3 of the canonical JSON encoding of `command`.
    pub digest: String,
    pub command: Command,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Receipt {
    pub instance: String,
    pub sequence: u64,
    pub digest: String,
    /// Unchanged by staging. Only committed canonical changes advance it.
    pub history_revision: u64,
    pub outcome: Outcome,
}

/// A durable source rejection consumes its sequence without committing history.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(tag = "status", rename_all = "kebab-case", deny_unknown_fields)]
pub enum Outcome {
    Applied,
    Rejected { message: String },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Source {
    pub provider: Provider,
    /// BLAKE3 of the adapter source identity. Never a native filesystem path.
    pub key: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Stamp {
    pub size_bytes: u64,
    pub modified_ns: i64,
    pub fingerprint: String,
    pub interpretation_version: u32,
}

/// One unchanged source and the stamp its committed contribution carries.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Observation {
    pub source: Source,
    pub stamp: Stamp,
}

/// A prefix of a committed source: its first `messages` messages, whose
/// [`chain::Chain`] value is `chain`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Base {
    pub messages: u64,
    pub chain: String,
    /// When set, the attempt's lineage holds only entries that are new or
    /// changed since the base, and this is [`chain::lineage`] of the source's
    /// whole lineage once they are applied. The service rejects the commit
    /// unless the lineage it then holds has this digest.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lineage: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Chat {
    /// Delivery context supplied by the history source.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub delivery: Option<mash_model::provenance::ChatOrigin>,
    pub id: String,
    pub source_session: Option<String>,
    pub title: Option<String>,
    pub project: Option<String>,
    /// The top folder of the main checkout `project` belongs to, when that
    /// is another folder: a linked worktree's main checkout, or the top of
    /// the checkout a subfolder is in. Read with the user's own `git` when
    /// the chat is indexed, so its project is the main checkout's. Older
    /// clients never send it. No search document or fingerprint uses it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub main_project: Option<String>,
    pub repository: Option<String>,
    pub created_at: Option<i64>,
    pub updated_at: Option<i64>,
    pub subagent: Option<Subagent>,
    pub ssh_copy: bool,
    pub enrichment: enrichment::Evidence,
    /// How the chat began. Older clients never send it.
    #[serde(
        default,
        skip_serializing_if = "mash_model::chat_start::ChatStart::is_unknown"
    )]
    pub started: mash_model::chat_start::ChatStart,
}

/// How much of an agent's history a scan reads.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Selection {
    /// Everything in the configured range (or more): a pass of `mash index`
    /// or of the watcher. The latest of these decides whether the agent's
    /// history is complete.
    #[default]
    Everything,
    /// A range more recent than the configured one (`--since-days`).
    Recent,
    /// Only the files that hold named sessions, as a memory save indexes the
    /// session it cites. Never authoritative.
    Sessions,
}

impl Selection {
    #[must_use]
    pub const fn is_everything(&self) -> bool {
        matches!(self, Self::Everything)
    }

    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Everything => "everything",
            Self::Recent => "recent",
            Self::Sessions => "sessions",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "kebab-case", deny_unknown_fields)]
pub enum Command {
    StartScan {
        scan: String,
        provider: Provider,
        interpretation_version: u32,
        /// Missing-source reconciliation is allowed only after complete discovery.
        authoritative: bool,
        /// Sources older than this cutoff remain retained when absent.
        cutoff_modified_ns: Option<i64>,
        /// How much of the agent's history the scan reads. Only a scan of
        /// everything decides whether history is complete. Older clients
        /// never send it.
        #[serde(default, skip_serializing_if = "Selection::is_everything")]
        selection: Selection,
    },
    BeginSource {
        scan: String,
        attempt: String,
        source: Source,
        stamp: Stamp,
        chat: Box<Chat>,
        /// The committed prefix this attempt continues: the messages that
        /// follow are the source's from position `base.messages` on. The
        /// service rejects the commit unless it holds that prefix. Protocol 2.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        base: Option<Base>,
    },
    AppendMessages {
        attempt: String,
        /// Exact count already staged for this attempt.
        offset: u64,
        /// Attachments must already be converted to retained metadata. Native
        /// file paths and inline provider payloads are rejected at this boundary.
        messages: Vec<NormalizedMessage>,
    },
    AppendAttachment {
        attempt: String,
        metadata: crate::attachments::Metadata,
        /// Base64 bytes, already retained and masked by the ingestion client.
        data: String,
    },
    /// Native Claude ancestry, including any parent-only nodes, in bounded chunks.
    AppendLineage {
        attempt: String,
        parents: crate::claude::Lineage,
    },
    CommitSource {
        attempt: String,
        messages: u64,
    },
    AbortSource {
        attempt: String,
    },
    /// An unchanged source participates in the scan without resending text.
    /// The service verifies the stamp against its committed contribution.
    ObserveSource {
        scan: String,
        source: Source,
        stamp: Stamp,
    },
    /// Up to [`MAX_OBSERVATIONS`] unchanged sources in one command, so an
    /// index that finds nothing new costs one service transaction per batch
    /// rather than one per source. Protocol 2 and later.
    ObserveSources {
        scan: String,
        sources: Vec<Observation>,
    },
    /// An incomplete source retains its previous committed contribution.
    RejectSource {
        scan: String,
        source: Source,
        stamp: Stamp,
    },
    /// A successfully parsed empty source removes only its own contribution.
    RemoveSource {
        scan: String,
        source: Source,
        stamp: Stamp,
    },
    FinishScan {
        scan: String,
        /// False discovery must never remove unobserved contributions.
        complete: bool,
    },
}

impl Command {
    /// The command's wire tag without identifiers or payload fields.
    pub const fn kind(&self) -> &'static str {
        match self {
            Self::StartScan { .. } => "start-scan",
            Self::BeginSource { .. } => "begin-source",
            Self::AppendMessages { .. } => "append-messages",
            Self::AppendAttachment { .. } => "append-attachment",
            Self::AppendLineage { .. } => "append-lineage",
            Self::CommitSource { .. } => "commit-source",
            Self::AbortSource { .. } => "abort-source",
            Self::ObserveSource { .. } => "observe-source",
            Self::ObserveSources { .. } => "observe-sources",
            Self::RejectSource { .. } => "reject-source",
            Self::RemoveSource { .. } => "remove-source",
            Self::FinishScan { .. } => "finish-scan",
        }
    }
}

impl Chat {
    pub fn from_parsed(chat: &crate::Chat) -> Result<Self, crate::AppError> {
        Ok(Self {
            delivery: chat.origin.delivery.clone(),
            id: chat.id.clone(),
            source_session: chat.source.session.clone(),
            title: chat.title.clone(),
            project: chat.project.clone(),
            main_project: chat
                .project
                .as_deref()
                .and_then(crate::parsers::main_project),
            repository: chat.repository.clone(),
            created_at: chat.created_at,
            updated_at: chat.updated_at,
            subagent: chat.origin.subagent.clone(),
            ssh_copy: chat.origin.ssh_copy,
            enrichment: enrichment::Evidence::capture(chat)?,
            started: chat.origin.started.clone(),
        })
    }
}

impl Source {
    pub fn from_native(provider: Provider, source: &crate::SourceIdentity) -> Self {
        Self {
            provider,
            key: blake3::hash(source.key().as_bytes()).to_hex().to_string(),
        }
    }
}

impl Stamp {
    /// The stamp of `provider`'s source, under that agent's interpretation.
    pub fn from_native(
        provider: Provider,
        stamp: &crate::SourceStamp,
    ) -> Result<Self, crate::AppError> {
        let (size, fingerprint) = stamp.checkpoint();
        Ok(Self {
            size_bytes: u64::try_from(size)
                .map_err(|_| crate::AppError::usage("negative source size"))?,
            modified_ns: stamp.activity_ns.unwrap_or(stamp.modified_ns),
            fingerprint: fingerprint.to_owned(),
            interpretation_version: crate::certificate::interpretation_version(provider),
        })
    }
}

#[cfg(test)]
mod tests;
