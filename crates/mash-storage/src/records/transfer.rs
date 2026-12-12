//! Portable canonical record rows. Computed freshness and search scores are absent.
use super::{Body, Evidence, Link, Receipt, Scope};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
pub enum Row {
    Owner {
        id: String,
    },
    Header {
        id: String,
        owner: String,
        kind: Kind,
        scope: Option<Scope>,
        revision: i64,
        forgotten: bool,
    },
    Revision {
        id: String,
        revision: i64,
        body: Body,
        recorded_at: i64,
        /// The scope a move took the record from, for a revision a move
        /// wrote.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        moved_from: Option<Scope>,
    },
    Evidence {
        id: String,
        revision: i64,
        position: i64,
        source: Evidence,
    },
    Link {
        link: Link,
    },
    Confirmation {
        id: String,
        revision: i64,
        message_id: String,
        confirmed_at: i64,
    },
    /// The person's review of one revision. `reviewer` is the machine that
    /// wrote it, absent when that is the archived machine itself;
    /// `related_node` holds the other record of a pair when another machine
    /// does.
    Review {
        id: String,
        revision: i64,
        action: super::review::Action,
        related_id: Option<String>,
        related_revision: Option<i64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        related_node: Option<String>,
        reviewed_at: i64,
        reviewer: Option<String>,
        via: super::review::Via,
        evidence_chat: Option<String>,
        evidence_message: Option<String>,
        operation_id: String,
    },
    Operation {
        id: String,
        digest: String,
        result: Receipt,
    },
    ExtractionOperation {
        id: String,
        digest: String,
        result: super::extraction::Result,
    },
    Checkpoint {
        scope: Scope,
        chat_id: String,
        source_fingerprint: String,
    },
}

impl Row {
    pub fn redact(&mut self, policy: crate::redaction::Policy) {
        match self {
            Self::Revision {
                body, moved_from, ..
            } => {
                body.redact(policy);
                if let Some(scope) = moved_from {
                    scope.redact(policy);
                }
            }
            Self::Evidence { source, .. } => source.quote = policy.text(&source.quote),
            Self::Header {
                scope: Some(Scope::Repository { identity }),
                ..
            } => *identity = policy.text(identity),
            Self::Header {
                scope: Some(Scope::LocalProject { path }),
                ..
            } => *path = policy.text(path),
            _ => {}
        }
    }
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    Decision,
    Preference,
    Note,
}

impl Kind {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Decision => "decision",
            Self::Preference => "preference",
            Self::Note => "note",
        }
    }
}
