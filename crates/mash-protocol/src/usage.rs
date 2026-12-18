//! Bounded client observations for the service-owned usage log.
use mash_model::{AppError, ErrorKind};
use serde::{Deserialize, Serialize};

pub const MAX_BATCH: usize = 32;
pub const MAX_RANKS: usize = 50;
pub const MAX_SUBJECTS: usize = 100;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize, schemars::JsonSchema)]
#[serde(rename_all = "snake_case")]
#[schemars(rename = "UsageCommand")]
pub enum Command {
    Search,
    View,
    ListChats,
    ListRecords,
    GetRecord,
    RecallRecords,
    Query,
    Analyze,
    Index,
    Status,
    Forget,
    Other,
}

impl Command {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Search => "search",
            Self::View => "view",
            Self::ListChats => "list_chats",
            Self::ListRecords => "list_records",
            Self::GetRecord => "get_record",
            Self::RecallRecords => "recall_records",
            Self::Query => "query",
            Self::Analyze => "analyze",
            Self::Index => "index",
            Self::Status => "status",
            Self::Forget => "forget",
            Self::Other => "other",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize, schemars::JsonSchema)]
#[serde(rename_all = "snake_case")]
#[schemars(rename = "UsageSurface")]
pub enum Surface {
    Cli,
    Mcp,
    Dashboard,
}

impl Surface {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Cli => "cli",
            Self::Mcp => "mcp",
            Self::Dashboard => "dashboard",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize, schemars::JsonSchema)]
#[serde(rename_all = "snake_case")]
#[schemars(rename = "UsageClient")]
pub enum Client {
    Codex,
    ClaudeCode,
    Copilot,
    OpenCode,
    Cursor,
    Antigravity,
    Raycast,
    Chrome,
    Edge,
    Firefox,
    Safari,
    WebKit,
    Other,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize, schemars::JsonSchema)]
#[serde(rename_all = "snake_case")]
#[schemars(rename = "UsageOutcome")]
pub enum Outcome {
    Ok,
    Error,
    Incomplete,
}

impl Outcome {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Ok => "ok",
            Self::Error => "error",
            Self::Incomplete => "incomplete",
        }
    }
}

/// Scope for a queue recorded by one installation of a machine. The service
/// derives it from the authenticated credential and its storage.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(rename = "UsageFence")]
pub struct Fence {
    pub source_id: String,
    pub generation: i64,
}

/// Scores in final result order. IDs and text stay out of this projection.
#[derive(Debug, Clone, Copy, PartialEq, Deserialize, Serialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(rename = "UsageRank")]
pub struct Rank {
    /// The zero-based position of this result in the observation's subjects.
    pub subject_index: Option<u32>,
    pub score: Option<f64>,
    pub fusion_score: Option<f64>,
    pub rerank_score: Option<f64>,
    pub lexical_score: Option<f64>,
    pub semantic_score: Option<f64>,
}

/// Exact references that let the service forget a diagnostic with its history.
/// The service checks that these names exist under the caller's group.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize, schemars::JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
#[schemars(rename = "UsageSubject")]
pub enum Subject {
    Chat { node: String, chat: String },
    Record { node: String, record: String },
}

impl Subject {
    fn is_bounded(&self) -> bool {
        let (node, id) = match self {
            Self::Chat { node, chat } => (node, chat),
            Self::Record { node, record } => (node, record),
        };
        !node.is_empty() && node.len() <= 128 && !id.is_empty() && id.len() <= 1024
    }
}

#[derive(Debug, Clone, PartialEq, Deserialize, Serialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(rename = "UsageObservation")]
pub struct Observation {
    /// The ID the client already put on any service requests for this call.
    pub call_id: String,
    pub at_ms: i64,
    pub command: Command,
    pub surface: Surface,
    pub client: Option<Client>,
    pub outcome: Outcome,
    pub error_kind: Option<ErrorKind>,
    pub duration_ms: u64,
    pub result_count: Option<u64>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub ranks: Vec<Rank>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub subjects: Vec<Subject>,
}

#[derive(Debug, Clone, PartialEq, Deserialize, Serialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(rename = "UsageUpload")]
pub struct Upload {
    pub fence: Fence,
    pub observations: Vec<Observation>,
}

impl Upload {
    pub fn validate(&self) -> Result<(), AppError> {
        let valid = self.observations.len() <= MAX_BATCH
            && self.observations.iter().all(|event| {
                event.call_id.len() == 32
                    && event
                        .call_id
                        .bytes()
                        .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
                    && event.ranks.len() <= MAX_RANKS
                    && event.ranks.iter().all(|rank| {
                        rank.subject_index.is_none_or(|index| {
                            usize::try_from(index).is_ok_and(|index| index < event.subjects.len())
                        })
                    })
                    && event.subjects.len() <= MAX_SUBJECTS
                    && event.subjects.iter().all(Subject::is_bounded)
            });
        if valid {
            Ok(())
        } else {
            Err(AppError::usage("Invalid usage observation batch."))
        }
    }
}

/// A durable acknowledgement. An erased or expired event can be discarded
/// from the queue as soon as the server acknowledges it.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(rename = "UsageReceipt")]
pub struct Receipt {
    pub acknowledged: Vec<String>,
}
