//! Versioned canonical input to Mash Insights. No provider storage fields cross this boundary.
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Dataset {
    pub format_version: u32,
    pub source_revision: String,
    pub sources: Vec<Source>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub warnings: Vec<String>,
    pub chats: Vec<Chat>,
    pub messages: Vec<Message>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tool_calls: Vec<super::ToolCall>,
    pub turns: Vec<Turn>,
    pub memories: Vec<Memory>,
    pub evidence: Vec<Evidence>,
    /// Scoped memories require selected evidence; evidence is restricted to this scope.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub scope: Option<super::QueryScope>,
    #[serde(default, skip_serializing_if = "super::selection::is_zero")]
    pub excluded_undated_messages: u64,
    /// User-role messages an agent or program wrote, which a text selection
    /// leaves out.
    #[serde(default, skip_serializing_if = "super::selection::is_zero")]
    pub excluded_automated_messages: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Source {
    pub id: String,
    pub node: String,
    pub revision: i64,
    pub record_revision: String,
    pub schema_version: i64,
    pub coverage: Coverage,
}

#[derive(Debug, Clone, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Coverage {
    Complete,
    Partial,
    Unknown,
}

#[derive(Debug, Clone, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Chat {
    pub source_id: String,
    pub id: String,
    pub agent: crate::provider::Provider,
    pub title: Option<String>,
    pub project: Option<String>,
    pub repository: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub project_key: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub project_name: Option<String>,
    pub started_at: Option<i64>,
    pub updated_at: Option<i64>,
    #[serde(default)]
    pub is_subagent: bool,
    /// How the chat began: `interactive`, `headless` or `unknown`.
    #[serde(default)]
    pub started: mash_model::chat_start::StartMode,
    /// The agent's own name for what started it (Codex `source`, Claude Code
    /// `entrypoint`), when recorded.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub started_via: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Message {
    pub source_id: String,
    pub id: String,
    pub chat_id: String,
    pub turn_id: Option<String>,
    pub ordinal: i64,
    pub role: crate::role::Role,
    pub content: String,
    /// Canonical dialogue override, including empty tool-only envelopes.
    /// Selected dialogue datasets already project `content` and omit this.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dialogue_text: Option<String>,
    pub created_at: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub requested_model_id: Option<String>,
    /// Who put the message into the chat.
    #[serde(
        default,
        skip_serializing_if = "mash_model::message_origin::MessageOrigin::is_person"
    )]
    pub origin: mash_model::message_origin::MessageOrigin,
}

#[derive(Debug, Clone, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Turn {
    pub source_id: String,
    pub id: String,
    pub chat_id: String,
    #[schemars(with = "String")]
    pub boundary: crate::silver::turns::Boundary,
    pub closed: bool,
    pub created_at: Option<i64>,
    pub updated_at: Option<i64>,
}

#[derive(Debug, Clone, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Memory {
    pub source_id: String,
    pub id: String,
    pub kind: crate::records::Kind,
    pub scope: String,
    pub revision: i64,
    pub body: String,
    pub recorded_at: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Evidence {
    pub source_id: String,
    pub record_id: String,
    pub revision: i64,
    pub chat_id: String,
    pub message_id: String,
    pub quote: String,
}
