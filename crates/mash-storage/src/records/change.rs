//! A change to a record, as a caller asks for it, and the service's receipt.
use rmcp::schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use super::{AssertionRelation, Body, Citation, Expected, Scope, matches, review};

/// The refusal of a revise or supersede that names another scope than the
/// record's. Content-free, so a client rebuilds it from its own text.
pub const SCOPE_UNCHANGED: &str = "scope cannot change on revise or supersede: give the record's own scope, as get_record shows it, or omit it; a record moves to another project through the projects tool";

/// Refusals of a record change a client may show in the service's words,
/// recognized only in exactly these forms.
pub const REFUSALS: [&str; 1] = [SCOPE_UNCHANGED];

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
        /// The record's own scope, when the caller repeats it; a revision
        /// never changes where a record applies, so another one is refused.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        scope: Option<Scope>,
        body: Body,
        evidence: Vec<Citation>,
    },
    Supersede {
        expected: Expected,
        /// The record's own scope, when the caller repeats it; the successor
        /// applies where the record it replaces did, so another one is refused.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        scope: Option<Scope>,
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
