//! Known history fields are typed; provider-owned tool payloads remain opaque JSON.
use serde::Deserialize;
use serde_json::Value;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    User,
    Assistant,
    System,
    Text,
    ResponseItem,
    EventMsg,
    ItemCompleted,
    TaskStarted,
    TaskComplete,
    SessionMeta,
    TurnContext,
    Message,
    FunctionCall,
    CustomToolCall,
    FunctionCallOutput,
    CustomToolCallOutput,
    Thinking,
    #[serde(rename = "toolCall")]
    ToolCall,
    ToolUse,
    ToolResult,
    InputText,
    OutputText,
    Image,
    InputImage,
    Document,
    /// Claude Code's context records; one kind is a message the person sent
    /// while the agent was working (`queued`).
    Attachment,
    #[default]
    #[serde(other)]
    Unknown,
}

impl Kind {
    const fn is_context(self) -> bool {
        matches!(
            self,
            Self::ToolUse
                | Self::Image
                | Self::InputImage
                | Self::Document
                | Self::ToolCall
                | Self::ToolResult
                | Self::Thinking
                | Self::EventMsg
                | Self::ItemCompleted
                | Self::TaskStarted
                | Self::TaskComplete
                | Self::Attachment
                | Self::Unknown
                | Self::System
        )
    }
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::User => "user",
            Self::Assistant => "assistant",
            Self::System => "system",
            Self::Text => "text",
            Self::ResponseItem => "response_item",
            Self::EventMsg => "event_msg",
            Self::ItemCompleted => "item_completed",
            Self::TaskStarted => "task_started",
            Self::TaskComplete => "task_complete",
            Self::SessionMeta => "session_meta",
            Self::TurnContext => "turn_context",
            Self::Message => "message",
            Self::FunctionCall => "function_call",
            Self::CustomToolCall => "custom_tool_call",
            Self::FunctionCallOutput => "function_call_output",
            Self::CustomToolCallOutput => "custom_tool_call_output",
            Self::Thinking => "thinking",
            Self::ToolCall => "toolCall",
            Self::ToolUse => "tool_use",
            Self::ToolResult => "tool_result",
            Self::InputText => "input_text",
            Self::OutputText => "output_text",
            Self::Image => "image",
            Self::InputImage => "input_image",
            Self::Document => "document",
            Self::Attachment => "attachment",
            Self::Unknown => "unknown",
        }
    }
}

#[derive(Default, Deserialize)]
pub struct Record {
    #[serde(rename = "type", default)]
    pub kind: Kind,
    pub uuid: Option<String>,
    pub timestamp: Option<String>,
    #[serde(rename = "sessionId")]
    pub session_id: Option<String>,
    #[serde(rename = "agentId")]
    pub agent_id: Option<String>,
    /// Claude Code marks every record of a subagent's transcript.
    #[serde(
        rename = "isSidechain",
        default,
        deserialize_with = "crate::subagent::lenient"
    )]
    pub is_sidechain: Option<bool>,
    #[serde(rename = "parentUuid", default, deserialize_with = "parent_link")]
    pub parent: ParentLink,
    pub subtype: Option<SystemSubtype>,
    /// Claude Code's own name for the session, on its `custom-title` records.
    #[serde(rename = "customTitle")]
    pub custom_title: Option<String>,
    #[serde(rename = "logicalParentUuid")]
    pub logical_parent: Option<String>,
    #[serde(rename = "compactMetadata")]
    pub compact_metadata: Option<CompactMetadata>,
    pub message: Option<Payload>,
    pub payload: Option<Payload>,
    /// Claude Code wrote this record itself: hook feedback, a skill body, an
    /// image caption.
    #[serde(rename = "isMeta", default)]
    pub is_meta: bool,
    /// The summary Claude Code wrote when it compacted the chat.
    #[serde(rename = "isCompactSummary", default)]
    pub is_compact_summary: bool,
    pub origin: Option<origin::Origin>,
    /// What an `attachment` record holds.
    pub attachment: Option<queued::Attachment>,
    /// What started the turn a user record belongs to.
    #[serde(
        rename = "turnOrigin",
        default,
        deserialize_with = "crate::subagent::lenient"
    )]
    pub turn_origin: Option<origin::TurnOrigin>,
    /// The Claude Code front end that ran the session (`crate::start`).
    #[serde(default, deserialize_with = "crate::subagent::lenient")]
    pub entrypoint: Option<String>,
    #[serde(flatten)]
    pub metadata: Metadata,
}

#[derive(Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SystemSubtype {
    CompactBoundary,
    StopHookSummary,
    #[default]
    #[serde(other)]
    Unknown,
}

#[derive(Deserialize)]
pub struct CompactMetadata {
    #[serde(rename = "preservedSegment")]
    pub preserved_segment: Option<PreservedSegment>,
}

#[derive(Deserialize)]
pub struct PreservedSegment {
    #[serde(rename = "tailUuid")]
    pub tail: String,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum ParentLink {
    #[default]
    Missing,
    Root,
    Parent(String),
}

fn parent_link<'de, D: serde::Deserializer<'de>>(deserializer: D) -> Result<ParentLink, D::Error> {
    Option::<String>::deserialize(deserializer)
        .map(|parent| parent.map_or(ParentLink::Root, ParentLink::Parent))
}

#[derive(Default, Deserialize)]
pub struct Metadata {
    pub cwd: Option<String>,
    pub git: Option<Git>,
}

#[derive(Deserialize)]
pub struct Git {
    pub repository_url: Option<String>,
}

#[derive(Default, Deserialize)]
pub struct Payload {
    pub model: Option<String>,
    #[serde(rename = "type", default)]
    pub kind: Kind,
    pub id: Option<String>,
    pub session_id: Option<String>,
    pub call_id: Option<String>,
    pub turn_id: Option<String>,
    pub thread_id: Option<String>,
    pub item: Option<CompletedItem>,
    pub role: Option<crate::role::Role>,
    pub name: Option<String>,
    pub content: Option<Content>,
    #[serde(default, deserialize_with = "opaque")]
    pub arguments: Option<Value>,
    #[serde(default, deserialize_with = "opaque")]
    pub input: Option<Value>,
    #[serde(default, deserialize_with = "opaque")]
    pub output: Option<Value>,
    /// What started a Codex session, on its `session_meta`.
    pub source: Option<crate::subagent::CodexSource>,
    #[serde(default, deserialize_with = "crate::subagent::lenient")]
    pub agent_nickname: Option<String>,
    #[serde(default, deserialize_with = "crate::subagent::lenient")]
    pub agent_role: Option<String>,
    /// Codex's description of a message's parts, on its `response_item`.
    #[serde(default, deserialize_with = "crate::subagent::lenient")]
    pub internal_chat_message_metadata_passthrough: Option<origin::Passthrough>,
    #[serde(flatten)]
    pub metadata: Metadata,
}

mod completed;
pub use completed::{AgentText, CompletedItem, UserText};
pub mod origin;
mod queued;
#[derive(Deserialize)]
#[serde(untagged)]
pub enum Content {
    Text(String),
    Blocks(Vec<Block>),
    Block(Box<Block>),
}

#[derive(Default, Deserialize)]
pub struct Block {
    pub source: Option<MediaSource>,
    pub image_url: Option<String>,
    pub title: Option<String>,
    #[serde(rename = "type", default)]
    pub kind: Kind,
    pub text: Option<String>,
    pub content: Option<Content>,
    pub thinking: Option<String>,
    pub name: Option<String>,
    /// A tool call's identity.
    pub id: Option<String>,
    /// The call a tool result answers.
    pub tool_use_id: Option<String>,
    pub is_error: Option<bool>,
    #[serde(default, deserialize_with = "opaque")]
    pub arguments: Option<Value>,
    #[serde(default, deserialize_with = "opaque")]
    pub input: Option<Value>,
}

#[derive(Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum MediaSource {
    Base64 {
        media_type: String,
        data: String,
    },
    Url {
        url: String,
    },
    #[serde(other)]
    Other,
}

impl Content {
    /// Tool-use and tool-result blocks, in block order.
    pub fn tools(&self) -> crate::tools::Activity {
        let mut activity = crate::tools::Activity::default();
        match self {
            Self::Text(_) => {}
            Self::Block(block) => activity.extend(block.tools()),
            Self::Blocks(blocks) => blocks
                .iter()
                .for_each(|block| activity.extend(block.tools())),
        }
        activity
    }
    pub fn attachments(&self) -> Vec<crate::attachments::Source> {
        match self {
            Self::Text(_) => Vec::new(),
            Self::Block(block) => block.attachment().into_iter().collect(),
            Self::Blocks(blocks) => blocks
                .iter()
                .filter_map(Block::attachment)
                .take(crate::attachments::MAX_FILES)
                .collect(),
        }
    }
    pub fn flatten(&self) -> Option<String> {
        match self {
            Self::Text(text) => Some(text.clone()),
            Self::Blocks(blocks) => {
                let parts = blocks.iter().filter_map(Block::flatten).collect::<Vec<_>>();
                (!parts.is_empty()).then(|| parts.join("\n"))
            }
            Self::Block(block) => block.flatten(),
        }
    }

    pub fn projected(&self) -> Option<(String, Option<String>)> {
        let content = self.flatten()?;
        match self {
            Self::Block(block) if block.kind.is_context() => Some((content, Some(String::new()))),
            Self::Blocks(blocks) if blocks.iter().any(|block| block.kind.is_context()) => {
                let projection = blocks
                    .iter()
                    .filter(|block| !block.kind.is_context())
                    .filter_map(Block::flatten)
                    .collect::<Vec<_>>()
                    .join("\n");
                Some((content, Some(projection)))
            }
            _ => Some((content, None)),
        }
    }
}

impl Block {
    fn tools(&self) -> crate::tools::Activity {
        match self.kind {
            Kind::ToolUse => crate::tools::Activity::call(
                self.name.as_deref(),
                self.id.as_deref(),
                self.input.as_ref(),
            ),
            Kind::ToolCall => crate::tools::Activity::call(
                self.name.as_deref(),
                self.id.as_deref(),
                self.arguments.as_ref(),
            ),
            Kind::ToolResult => {
                crate::tools::Activity::result(self.tool_use_id.as_deref(), self.is_error)
            }
            _ => crate::tools::Activity::default(),
        }
    }
    fn attachment(&self) -> Option<crate::attachments::Source> {
        if !matches!(self.kind, Kind::Image | Kind::InputImage | Kind::Document) {
            return None;
        }
        let name = self
            .title
            .as_deref()
            .unwrap_or(if self.kind == Kind::Document {
                "document"
            } else {
                "image"
            });
        Some(match &self.source {
            Some(MediaSource::Base64 { media_type, data }) => crate::attachments::Source::Base64 {
                name: name.into(),
                media_type: media_type.clone(),
                data: data.clone(),
            },
            Some(MediaSource::Url { url }) => crate::attachments::url(name, url),
            _ => self.image_url.as_deref().map_or_else(
                || crate::attachments::Source::External {
                    name: name.into(),
                    media_type: "application/octet-stream".into(),
                },
                |url| crate::attachments::url(name, url),
            ),
        })
    }
    fn flatten(&self) -> Option<String> {
        if let Some(text) = self.text.as_ref().or(match self.content.as_ref() {
            Some(Content::Text(text)) => Some(text),
            _ => None,
        }) {
            return Some(text.clone());
        }
        match self.kind {
            Kind::Image | Kind::InputImage | Kind::Document => Some(format!(
                "[Attachment: {}]",
                self.title
                    .as_deref()
                    .unwrap_or(if self.kind == Kind::Document {
                        "document"
                    } else {
                        "image"
                    })
            )),
            // Claude Code often stores thinking as a signature with no text.
            // The record stays a message all the same: later messages name
            // it as their parent, and readers hide a step with nothing in it.
            Kind::Thinking => self
                .thinking
                .as_ref()
                .map(|thinking| format!("[Thinking] {thinking}")),
            Kind::ToolCall | Kind::ToolUse => {
                let input = if self.kind == Kind::ToolCall {
                    &self.arguments
                } else {
                    &self.input
                };
                Some(format!(
                    "Tool {}: {}",
                    self.name.as_deref().unwrap_or("unknown"),
                    input.as_ref().map_or_else(String::new, stringify)
                ))
            }
            Kind::ToolResult => self.content.as_ref().and_then(Content::flatten),
            _ => None,
        }
    }
}

pub fn stringify(value: &Value) -> String {
    value
        .as_str()
        .map_or_else(|| value.to_string(), str::to_owned)
}

// A present JSON null is tool data, distinct from an absent field.
fn opaque<'de, D: serde::Deserializer<'de>>(input: D) -> Result<Option<Value>, D::Error> {
    Value::deserialize(input).map(Some)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn projections_include_known_prose_and_preserve_unknown_blocks_only_as_context() {
        let content: Content = serde_json::from_str(
            r#"[
            {"type":"text","text":"spoken answer"},
            {"type":"input_text","text":"request"},
            {"type":"output_text","text":"response"},
            {"type":"future_tool_kind","text":"opaque instructions"},
            {"type":"thinking","thinking":"internal reasoning"},
            {"type":"toolCall","name":"shell","arguments":"private command"}
        ]"#,
        )
        .unwrap();
        let (canonical, projection) = content.projected().unwrap();
        assert!(canonical.contains("opaque instructions"));
        assert!(canonical.contains("internal reasoning"));
        assert!(canonical.contains("private command"));
        assert_eq!(
            projection.as_deref(),
            Some("spoken answer\nrequest\nresponse")
        );
    }

    #[test]
    fn records_the_agent_wrote_for_the_person_are_recognised() {
        let injected = [
            r#"{"type":"user","isMeta":true,"message":{"role":"user","content":"Stop hook feedback: keep going"}}"#,
            r#"{"type":"user","isCompactSummary":true,"message":{"role":"user","content":"summary"}}"#,
            r#"{"type":"user","origin":{"kind":"task-notification","producer":"session-task"},"message":{"role":"user","content":"done"}}"#,
        ];
        for line in injected {
            assert!(
                serde_json::from_str::<Record>(line).unwrap().injected(),
                "{line}"
            );
        }
        let typed = [
            r#"{"type":"user","isMeta":false,"origin":{"kind":"human"},"message":{"role":"user","content":"hello"}}"#,
            r#"{"type":"user","origin":{"kind":"a-future-kind"},"message":{"role":"user","content":"hello"}}"#,
            // Another meaning of the same field name must not reject the record.
            r#"{"type":"user","origin":{"host":"github.com","remote":"a/b"},"message":{"role":"user","content":"hello"}}"#,
            r#"{"type":"user","origin":"cli","message":{"role":"user","content":"hello"}}"#,
            r#"{"type":"user","origin":null,"message":{"role":"user","content":"hello"}}"#,
        ];
        for line in typed {
            assert!(
                !serde_json::from_str::<Record>(line).unwrap().injected(),
                "{line}"
            );
        }
    }

    #[test]
    fn thinking_without_text_stays_a_message_for_ancestry() {
        let empty: Content =
            serde_json::from_str(r#"[{"type":"thinking","thinking":"","signature":"abc"}]"#)
                .unwrap();
        assert_eq!(
            empty.projected(),
            Some(("[Thinking] ".into(), Some(String::new())))
        );
        let kept: Content =
            serde_json::from_str(r#"[{"type":"thinking","thinking":"weigh both"}]"#).unwrap();
        assert_eq!(
            kept.projected(),
            Some(("[Thinking] weigh both".into(), Some(String::new())))
        );
    }

    #[test]
    fn typed_history_accepts_evolving_fields_and_preserves_opaque_tool_data() {
        let record: Record = serde_json::from_str(r#"{"type":"response_item","new_field":true,"payload":{"type":"custom_tool_call","input":{"nested":[null,3,true]},"role":"future-role"}}"#).unwrap();
        let payload = record.payload.unwrap();
        assert_eq!(payload.kind, Kind::CustomToolCall);
        assert_eq!(
            payload.role.unwrap(),
            crate::role::Role::Other("future-role".into())
        );
        assert_eq!(
            stringify(payload.input.as_ref().unwrap()),
            r#"{"nested":[null,3,true]}"#
        );
        let record: Record = serde_json::from_str(
            r#"{"type":"future_event","payload":{"type":"future_payload","output":null}}"#,
        )
        .unwrap();
        assert_eq!(record.kind, Kind::Unknown);
        assert_eq!(
            stringify(record.payload.unwrap().output.as_ref().unwrap()),
            "null"
        );
        assert!(
            serde_json::from_str::<Record>(
                r#"{"type":"user","message":{"role":3,"content":"text"}}"#
            )
            .is_err()
        );
    }
}
