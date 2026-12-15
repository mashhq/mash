//! Typed interpretations of native chat history, distinct from source messages.
use rmcp::schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::AppError;
pub mod capture;
pub mod citation;
mod details;
pub mod extraction;
mod field;
mod hygiene;
mod listing;
pub mod matches;
pub mod moving;
pub mod queue;
mod reads;
pub mod recall;
pub mod review;
pub mod transfer;

pub use details::{DecidedBy, DecisionState, Details, NoteState, PreferenceState};
pub use field::Field;
pub use listing::{Cursor, Get, List, Page, Recalled};
pub use mash_model::topic_icon::TopicIcon;
pub use reads::Reads;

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

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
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
    /// What it is about, from the fixed list of topic icons; optional.
    #[serde(default, skip_serializing_if = "TopicIcon::unset")]
    pub icon: Option<TopicIcon>,
}

impl Body {
    pub fn applies_at(&self, timestamp: i64) -> bool {
        self.details.current() && self.effective_at.is_none_or(|start| start <= timestamp)
    }

    pub fn validate(&self) -> Result<(), AppError> {
        bounded_text(&self.statement, 4096, "statement")?;
        bounded_text(&self.recorded_by, 256, "recorded_by")?;
        TopicIcon::check(self.icon, "icon")?;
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
    /// The person's decision about a record on any machine in the group. It
    /// is stored beside the record and never changes what its owner wrote.
    Review {
        expected: Expected,
        /// The machine that holds the record, when it is not this one.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        node_id: Option<String>,
        decision: review::Action,
        /// For `holds` and `both_hold`: the other record of the pair, with
        /// its `node_id` when another machine holds it.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        target: Option<review::Target>,
        /// The person's own message deciding it.
        evidence: Vec<Citation>,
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
    /// The machine that holds `related`, when it is not this record's: a
    /// review of a pair that may conflict can name two machines.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub related_node: Option<String>,
    #[serde(default)]
    pub reused: bool,
    /// After a create, revise or supersede: current records on any machine
    /// of the group about the same subject that may say something
    /// different. Suggestions only, worked out when the answer is made and
    /// never stored with it: nothing is linked or changed.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub may_conflict: Vec<matches::MayConflict>,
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
    /// The scope the record had before this revision moved it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub moved_from: Option<Scope>,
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
    /// How often it was read, when the request asked with `reads`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reads: Option<Reads>,
    /// The project it belongs to, resolved from its scope when it is read:
    /// `scope` stays the address or folder it was saved under.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub project: Option<crate::projects::Reference>,
    /// The topic icon to draw it with, where a reader draws one (the
    /// dashboard): the one its saver chose, else the nearest of the list by
    /// the installed embedding model. The service never fills it in.
    #[serde(default, skip_serializing_if = "TopicIcon::unset")]
    pub icon: Option<TopicIcon>,
    /// The person's reviews of the current revision. `keep` and `withdraw`
    /// are already applied to how that revision reads here.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub reviews: Vec<review::Applied>,
}

impl Change {
    pub fn citations_mut(&mut self) -> Option<&mut Vec<Citation>> {
        match self {
            Self::Create { evidence, .. }
            | Self::Revise { evidence, .. }
            | Self::Supersede { evidence, .. }
            | Self::Confirm { evidence, .. }
            | Self::Review { evidence, .. } => Some(evidence),
            Self::Link { .. } | Self::Forget { .. } => None,
        }
    }

    /// Sessions cited by `session_id`: found in history, which may need ingesting first.
    pub fn cited_sessions(&self) -> std::collections::BTreeSet<&str> {
        match self {
            Self::Create { evidence, .. }
            | Self::Revise { evidence, .. }
            | Self::Supersede { evidence, .. }
            | Self::Confirm { evidence, .. }
            | Self::Review { evidence, .. } => evidence
                .iter()
                .filter_map(|citation| citation.session_id.as_deref())
                .collect(),
            Self::Link { .. } | Self::Forget { .. } => std::collections::BTreeSet::new(),
        }
    }
}

impl Scope {
    pub fn redact(&mut self, policy: crate::redaction::Policy) {
        match self {
            Self::Repository { identity } => *identity = policy.text(identity),
            Self::LocalProject { path } => *path = policy.text(path),
            Self::Personal | Self::Chat { .. } => {}
        }
    }
}

impl Record {
    pub fn redact(&mut self, policy: crate::redaction::Policy) {
        self.scope.redact(policy);
        for revision in &mut self.revisions {
            if let Some(scope) = &mut revision.moved_from {
                scope.redact(policy);
            }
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
