//! Typed interpretations of native chat history, distinct from source messages.
use rmcp::schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::AppError;
pub mod capture;
mod details;
pub mod extraction;
mod field;
mod hygiene;
pub mod matches;
pub mod recall;
pub mod transfer;

pub use details::{DecidedBy, DecisionState, Details, NoteState, PreferenceState};
pub use field::Field;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum Scope {
    Personal,
    Repository { identity: String },
    LocalProject { path: String },
    Chat { id: String },
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Review {
    #[default]
    Candidate,
    Established,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    Decision,
    Preference,
    Note,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Lifecycle {
    Proposed,
    Accepted,
    Active,
    Superseded,
    Withdrawn,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Body {
    /// The decision, preference or note itself, in a sentence or two.
    pub statement: String,
    /// Why, when known.
    #[serde(default)]
    pub rationale: String,
    #[serde(default)]
    pub review: Review,
    /// Its kind and state, with that kind's own fields and nothing else.
    pub details: Details,
    /// When the choice applied, in Unix milliseconds; unknown stays null.
    pub effective_at: Option<i64>,
    /// Who is recording, such as the agent's name; in `body`, not in `details`.
    /// Attribution supplied by the caller, not authenticated human identity.
    pub recorded_by: String,
}

impl Body {
    pub fn applies_at(&self, timestamp: i64) -> bool {
        self.details.current() && self.effective_at.is_none_or(|start| start <= timestamp)
    }

    pub fn validate(&self) -> Result<(), AppError> {
        bounded_text(&self.statement, 4096, "statement")?;
        bounded_text(&self.recorded_by, 256, "recorded_by")?;
        // Notes exist only because the person asked for one, so nothing
        // proposes them for review: a candidate note would be an agent's guess.
        if matches!(self.details, Details::Note { .. }) && self.review != Review::Established {
            return Err(AppError::usage(
                "a note is saved only when the person asks for it, so it must be established",
            ));
        }
        if self.rationale.len() > 8192 {
            return Err(AppError::usage("rationale exceeds 8192 bytes"));
        }
        let encoded = encode(self)?;
        if encoded.len() > 16384 {
            return Err(AppError::usage("record body exceeds 16384 bytes"));
        }
        if crate::redaction::private(&encoded) != encoded {
            return Err(AppError::usage(
                "record text must not contain private spans",
            ));
        }
        Ok(())
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum EvidenceUse {
    #[default]
    Context,
    /// Caller asserts this is the person's endorsement, not an injected report.
    Endorsement,
    Report,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Citation {
    /// A retained message ID. Leave empty when citing by `session_id`.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub message_id: String,
    /// The citing agent's own session: its host session ID or chat ID. Mash
    /// cites the latest retained message in that chat containing the quote.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub session_id: Option<String>,
    pub quote: String,
    #[serde(default)]
    pub purpose: EvidenceUse,
    pub expected_fingerprint: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Expected {
    pub id: String,
    pub revision: i64,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum DuplicatePolicy {
    #[default]
    Report,
    Reuse,
}

impl DuplicatePolicy {
    pub const fn is_report(&self) -> bool {
        matches!(self, Self::Report)
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "action", rename_all = "snake_case", deny_unknown_fields)]
pub enum Change {
    Link {
        expected: Expected,
        target: Expected,
        relation: AssertionRelation,
    },
    Create {
        scope: Scope,
        body: Body,
        evidence: Vec<Citation>,
        #[serde(default, skip_serializing_if = "DuplicatePolicy::is_report")]
        on_duplicate: DuplicatePolicy,
    },
    Revise {
        expected: Expected,
        body: Body,
        evidence: Vec<Citation>,
    },
    Supersede {
        expected: Expected,
        body: Body,
        evidence: Vec<Citation>,
    },
    Confirm {
        expected: Expected,
        evidence: Vec<Citation>,
    },
    Forget {
        expected: Expected,
    },
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Mutation {
    /// A stable ID for this change, here at the top level beside `change`, so a retry is safe.
    pub operation_id: String,
    /// What to do; `action` decides which of the other fields apply.
    pub change: Change,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct Receipt {
    pub record_id: String,
    pub revision: i64,
    pub related: Option<Expected>,
    #[serde(default)]
    pub reused: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, schemars::JsonSchema)]
#[schemars(rename = "RecordEvidence")]
pub struct Evidence {
    pub chat_id: String,
    pub message_id: String,
    pub fingerprint: String,
    pub quote: String,
    /// Unknown for records written before evidence provenance was retained.
    #[serde(default)]
    pub purpose: Option<EvidenceUse>,
    #[serde(default)]
    pub source_role: Option<crate::role::Role>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct Confirmation {
    pub message_id: String,
    pub confirmed_at: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize, schemars::JsonSchema)]
pub struct RecordRevision {
    pub revision: i64,
    pub body: Body,
    pub recorded_at: i64,
    pub evidence: Vec<Evidence>,
    pub evidence_current: bool,
    pub confirmations: u32,
    pub confirmation_history: Vec<Confirmation>,
}

#[derive(Debug, Clone, Serialize, Deserialize, schemars::JsonSchema)]
pub struct Record {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub node_id: Option<String>,
    pub id: String,
    pub owner: String,
    pub scope: Scope,
    pub current_revision: i64,
    pub revisions: Vec<RecordRevision>,
    pub links: Vec<Link>,
    pub conflicted: bool,
    pub next_before_revision: Option<i64>,
    pub next_link_offset: Option<usize>,
    /// Since when the current statement holds (Unix ms): its effective time,
    /// else its earliest cited message.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub valid_from: Option<i64>,
    /// When it stopped holding: its successor's effective time, or when it was
    /// superseded or withdrawn. Only such records have one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub valid_until: Option<i64>,
    /// The agent whose chat first supports the record.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub agent: Option<crate::provider::Provider>,
    /// In a ranked list: where the query's words were found.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub matched: Vec<Field>,
}

impl Change {
    pub fn citations_mut(&mut self) -> Option<&mut Vec<Citation>> {
        match self {
            Self::Create { evidence, .. }
            | Self::Revise { evidence, .. }
            | Self::Supersede { evidence, .. }
            | Self::Confirm { evidence, .. } => Some(evidence),
            Self::Link { .. } | Self::Forget { .. } => None,
        }
    }

    /// Session citations require ingestion to acknowledge current history first.
    pub fn has_session_citations(&self) -> bool {
        match self {
            Self::Create { evidence, .. }
            | Self::Revise { evidence, .. }
            | Self::Supersede { evidence, .. }
            | Self::Confirm { evidence, .. } => evidence
                .iter()
                .any(|citation| citation.session_id.is_some()),
            Self::Link { .. } | Self::Forget { .. } => false,
        }
    }
}

impl Record {
    pub fn redact(&mut self, policy: crate::redaction::Policy) {
        match &mut self.scope {
            Scope::Repository { identity } => *identity = policy.text(identity),
            Scope::LocalProject { path } => *path = policy.text(path),
            Scope::Personal | Scope::Chat { .. } => {}
        }
        for revision in &mut self.revisions {
            revision.body.redact(policy);
            for source in &mut revision.evidence {
                source.quote = policy.text(&source.quote);
            }
        }
    }
}

impl Body {
    pub fn redact(&mut self, policy: crate::redaction::Policy) {
        let body = self;
        body.statement = policy.text(&body.statement);
        body.rationale = policy.text(&body.rationale);
        body.recorded_by = policy.text(&body.recorded_by);
        match &mut body.details {
            Details::Decision {
                alternatives,
                consequences,
                ..
            } => {
                for text in alternatives.iter_mut().chain(consequences.iter_mut()) {
                    *text = policy.text(text);
                }
            }
            Details::Preference { conditions, .. } => {
                for text in conditions {
                    *text = policy.text(text);
                }
            }
            Details::Note { .. } => {}
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, schemars::JsonSchema)]
pub struct Link {
    pub source_id: String,
    pub target_id: String,
    pub relation: Relation,
}
#[derive(Debug, Clone, Copy, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Relation {
    Supersedes,
    Supports,
    Contradicts,
}

/// Explicit interpretation by the caller; never inferred from similar wording.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum AssertionRelation {
    Supports,
    Contradicts,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct List {
    #[serde(default)]
    pub shared: bool,
    pub node_id: Option<String>,
    pub cursor: Option<Cursor>,
    pub scope: Option<Scope>,
    pub query: Option<String>,
    /// With `query`: find its words in the statement, reason or quotes
    /// instead of the exact phrase in the statement, and order by relevance
    /// instead of newest first. Each record then says where it `matched`.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub ranked: bool,
    pub kind: Option<Kind>,
    pub state: Option<Lifecycle>,
    pub review: Option<Review>,
    /// Records citing this chat in any retained revision, regardless of scope.
    pub chat: Option<String>,
    /// Records whose first supporting chat was with this agent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub agent: Option<crate::provider::Provider>,
    /// Records that held at this time (Unix ms): those whose `valid_from` is
    /// at or before it and whose `valid_until` is after it or absent. Ones
    /// superseded or withdrawn since are included, as they read now; ones
    /// whose start is unknown are not.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(range(min = 0))]
    pub as_of: Option<i64>,
    /// Records citing any of these chats, at most 50, like `chat`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    #[schemars(length(max = 50))]
    pub chats: Vec<String>,
    #[serde(default)]
    pub include_inactive: bool,
    #[serde(default)]
    #[schemars(range(max = 100_000))]
    pub offset: usize,
    #[schemars(range(min = 1, max = 100))]
    pub limit: Option<usize>,
}

#[derive(Debug, Clone, Serialize, Deserialize, schemars::JsonSchema)]
pub struct Page {
    pub records: Vec<Record>,
    pub next_offset: Option<usize>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub next_cursor: Option<Cursor>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Cursor {
    pub node_id: String,
    pub offset: usize,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Get {
    pub id: String,
    #[serde(default)]
    pub history: bool,
    pub node_id: Option<String>,
    /// Continue history strictly before the returned revision cursor.
    pub before_revision: Option<i64>,
    /// History page size, default 8, maximum 20.
    pub limit: Option<usize>,
    #[serde(default)]
    pub link_offset: usize,
}

pub fn bounded(value: &str, max: usize, field: &str) -> Result<(), AppError> {
    if value.trim().is_empty() || value.len() > max || value.contains('\0') {
        return Err(AppError::usage(format!(
            "{field} must contain 1 to {max} bytes and no NUL"
        )));
    }
    Ok(())
}

/// Canonical memory text may contain every Unicode scalar, including NUL.
pub fn bounded_text(value: &str, max: usize, field: &str) -> Result<(), AppError> {
    if value.trim().is_empty() || value.len() > max {
        return Err(AppError::usage(format!(
            "{field} must contain 1 to {max} bytes"
        )));
    }
    Ok(())
}

pub fn conflict(message: &str) -> AppError {
    AppError::new(12, crate::ErrorKind::Conflict, message, false)
}

pub fn encode(value: &impl Serialize) -> Result<String, AppError> {
    serde_json::to_string(value).map_err(|_| AppError::internal("serialize native record"))
}

pub fn decode<T: serde::de::DeserializeOwned>(value: &str) -> Result<T, AppError> {
    serde_json::from_str(value).map_err(|_| AppError::database_data("invalid native record data"))
}
