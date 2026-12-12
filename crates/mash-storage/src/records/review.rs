//! The person's decision about one revision of a record: a review. Any
//! machine in the group may write one, for a record any of them owns. It
//! never changes what the owner wrote; a record reads differently only while
//! the reviewed revision is its current one.
use super::Citation;
use rmcp::schemars::{self, JsonSchema};
use serde::{Deserialize, Serialize};

/// What the person decided.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
#[schemars(rename = "RecordReviewAction")]
pub enum Action {
    /// A candidate is what the person meant: it reads as established.
    Keep,
    /// The record no longer holds: it reads as withdrawn from now.
    Withdraw,
    /// Of two records that contradict, or that the queue says may conflict,
    /// this one holds: the other reads as withdrawn.
    Holds,
    /// Two records linked as contradicting, or that may conflict, both hold:
    /// they stop being reported as conflicting.
    BothHold,
    /// An established record still holds: it is not asked about again for
    /// 90 days.
    StillHolds,
}

impl Action {
    pub const fn name(self) -> &'static str {
        match self {
            Self::Keep => "keep",
            Self::Withdraw => "withdraw",
            Self::Holds => "holds",
            Self::BothHold => "both_hold",
            Self::StillHolds => "still_holds",
        }
    }

    /// Whether the decision is about a pair of records.
    pub const fn pairs(self) -> bool {
        matches!(self, Self::Holds | Self::BothHold)
    }
}

/// Where the decision was made. Attribution, as `recorded_by` is: the
/// dashboard's is the signed-in person's click, an agent's cites the
/// person's own message.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
#[schemars(rename = "RecordReviewVia")]
pub enum Via {
    Dashboard,
    Agent,
}

impl Via {
    pub const fn name(self) -> &'static str {
        match self {
            Self::Dashboard => "dashboard",
            Self::Agent => "agent",
        }
    }
}

/// The reviewed record, or the other record of a pair, at the revision the
/// person saw.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(rename = "RecordReviewTarget")]
pub struct Target {
    /// The machine that holds the record; the caller's own when absent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub node_id: Option<String>,
    pub id: String,
    pub revision: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(rename = "RecordReviewRequest")]
pub struct Request {
    /// A stable ID for this decision, so a retry is safe.
    pub operation_id: String,
    pub record: Target,
    pub action: Action,
    /// For `holds` and `both_hold`: the other record of the pair at the
    /// revision the person saw. A pair linked as contradicting is on one
    /// machine; a pair that may conflict may be on two.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub related: Option<Target>,
    pub via: Via,
    /// An agent's review cites the person's own message deciding it, in a
    /// chat on the calling machine. The dashboard's cites nothing.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub evidence: Vec<Citation>,
}

/// A review of a record's current revision, as the record shows it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[schemars(rename = "RecordReview")]
pub struct Applied {
    pub action: Action,
    /// When it was made (Unix ms).
    pub reviewed_at: i64,
    pub via: Via,
    /// The machine whose credential wrote it.
    pub reviewer_node: String,
    /// The other record of a pair.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub related_id: Option<String>,
    /// The machine that holds the other record, when it is not this
    /// record's.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub related_node: Option<String>,
}
