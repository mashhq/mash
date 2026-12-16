//! Who put a user record into a chat, from the fields the agents record about
//! it. A record no field attributes to anything else stays the person's.
use super::{Kind, Record};
use crate::MessageOrigin;
use serde::Deserialize;

impl Record {
    /// A record the agent wrote into the person's side of the chat. It stays
    /// in history and is never their dialogue.
    pub fn injected(&self) -> bool {
        self.is_meta
            || self.is_compact_summary
            || matches!(
                self.origin,
                Some(Origin::Known {
                    kind: Some(OriginKind::TaskNotification)
                })
            )
    }
}

/// Who a user record came from. Any other shape under this name is accepted
/// and ignored, so a provider reusing the field never rejects a record.
#[derive(Deserialize)]
#[serde(untagged)]
pub enum Origin {
    Known {
        #[serde(default)]
        kind: Option<OriginKind>,
    },
    Unrecognized(serde::de::IgnoredAny),
}

#[derive(PartialEq, Eq, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum OriginKind {
    Human,
    TaskNotification,
    Peer,
    Coordinator,
    #[serde(other)]
    Other,
}

impl Record {
    /// Claude Code marks every record of a subagent's transcript.
    pub fn in_subagent(&self) -> bool {
        self.is_sidechain == Some(true)
    }

    /// The record itself says the person wrote it.
    pub fn says_person(&self) -> bool {
        matches!(
            &self.origin,
            Some(Origin::Known {
                kind: Some(OriginKind::Human)
            })
        ) || self.queued_by_person().is_some()
    }
}

/// Claude Code's `turnOrigin`: what started the turn a record belongs to.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TurnOrigin {
    Human,
    TaskNotification,
    Peer,
    Scheduled,
    Sdk,
    HostSynthetic,
    System,
    #[serde(other)]
    Other,
}

/// The markers Claude Code writes when the person stops a turn. The stop is
/// the person's, the text is not.
const INTERRUPTIONS: [&str; 2] = [
    "[Request interrupted by user]",
    "[Request interrupted by user for tool use]",
];

impl Record {
    /// A Claude Code user record's origin. The person's own `origin` wins over
    /// the turn's, which a queued prompt shares with the turn it joined.
    pub fn message_origin(&self, content: &str) -> MessageOrigin {
        if self.kind != Kind::User {
            return MessageOrigin::Person;
        }
        if self.is_compact_summary {
            return MessageOrigin::Harness;
        }
        let kind = match &self.origin {
            Some(Origin::Known { kind }) => kind.as_ref(),
            _ => None,
        };
        match kind {
            Some(OriginKind::Peer | OriginKind::Coordinator) => return MessageOrigin::Agent,
            Some(OriginKind::TaskNotification) => return MessageOrigin::Notification,
            _ if self.is_meta => return MessageOrigin::Harness,
            Some(OriginKind::Human) => return MessageOrigin::Person,
            _ => {}
        }
        match self.turn_origin {
            Some(TurnOrigin::TaskNotification) => MessageOrigin::Notification,
            Some(TurnOrigin::Peer) => MessageOrigin::Agent,
            Some(TurnOrigin::Scheduled) => MessageOrigin::Schedule,
            Some(TurnOrigin::Sdk) => MessageOrigin::Program,
            Some(TurnOrigin::HostSynthetic | TurnOrigin::System) => MessageOrigin::Harness,
            _ if INTERRUPTIONS.contains(&content.trim()) => MessageOrigin::Harness,
            _ => MessageOrigin::Person,
        }
    }
}

/// Codex's `internal_chat_message_metadata_passthrough` on a stored message.
#[derive(Debug, Default, Deserialize)]
pub struct Passthrough {
    #[serde(default)]
    content_item_kinds: Vec<String>,
}

/// Kinds of message part Codex writes itself: goal reminders, AGENTS.md and
/// environment context, app page context and selected skill instructions.
const CODEX_CONTEXT: [&str; 5] = [
    "goal.",
    "agents_md.",
    "environments.",
    "additional_content.",
    "skills.",
];

impl Passthrough {
    /// A message is Codex's own when every part is a known kind of context.
    /// Any part of the person's (`user.`), or of a kind not known here, keeps
    /// the message theirs.
    pub fn origin(&self) -> MessageOrigin {
        let context = |kind: &String| CODEX_CONTEXT.iter().any(|prefix| kind.starts_with(prefix));
        if !self.content_item_kinds.is_empty() && self.content_item_kinds.iter().all(context) {
            MessageOrigin::Harness
        } else {
            MessageOrigin::Person
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn claude(line: &str) -> MessageOrigin {
        let record: Record = serde_json::from_str(line).unwrap();
        let content = record
            .message
            .as_ref()
            .and_then(|message| message.content.as_ref())
            .and_then(super::super::Content::flatten)
            .unwrap_or_default();
        record.message_origin(&content)
    }

    #[test]
    fn claude_records_take_their_origin_from_recorded_fields() {
        let cases = [
            (
                r#"{"type":"user","origin":{"kind":"human"},"turnOrigin":"human","message":{"role":"user","content":"fix it"}}"#,
                MessageOrigin::Person,
            ),
            (
                r#"{"type":"user","isCompactSummary":true,"isVisibleInTranscriptOnly":true,"message":{"role":"user","content":"This session is being continued"}}"#,
                MessageOrigin::Harness,
            ),
            (
                r#"{"type":"user","isMeta":true,"message":{"role":"user","content":"Stop hook feedback: keep going"}}"#,
                MessageOrigin::Harness,
            ),
            (
                r#"{"type":"user","isMeta":true,"origin":{"kind":"peer","from":"uds:/run/x"},"turnOrigin":"peer","message":{"role":"user","content":"<cross-session-message>hi</cross-session-message>"}}"#,
                MessageOrigin::Agent,
            ),
            (
                r#"{"type":"user","origin":{"kind":"task-notification","producer":"session-task"},"turnOrigin":"task_notification","message":{"role":"user","content":"<task-notification>done</task-notification>"}}"#,
                MessageOrigin::Notification,
            ),
            (
                r#"{"type":"user","turnOrigin":"scheduled","message":{"role":"user","content":"check the build"}}"#,
                MessageOrigin::Schedule,
            ),
            (
                r#"{"type":"user","turnOrigin":"sdk","promptSource":"sdk","message":{"role":"user","content":"You are summarising changes in a pull request"}}"#,
                MessageOrigin::Program,
            ),
            (
                r#"{"type":"user","turnOrigin":"host_synthetic","message":{"role":"user","content":"<system-reminder>linked</system-reminder>"}}"#,
                MessageOrigin::Harness,
            ),
            (
                r#"{"type":"user","message":{"role":"user","content":[{"type":"text","text":"[Request interrupted by user for tool use]"}]}}"#,
                MessageOrigin::Harness,
            ),
            (
                r#"{"type":"user","message":{"role":"user","content":"[Request interrupted by user]"}}"#,
                MessageOrigin::Harness,
            ),
            // A queued prompt joins a turn something else started.
            (
                r#"{"type":"user","origin":{"kind":"human"},"turnOrigin":"task_notification","message":{"role":"user","content":"and also this"}}"#,
                MessageOrigin::Person,
            ),
            // Nothing recorded, an unknown kind or turn, or a quoted marker.
            (
                r#"{"type":"user","message":{"role":"user","content":"hello"}}"#,
                MessageOrigin::Person,
            ),
            (
                r#"{"type":"user","origin":{"kind":"a-future-kind"},"turnOrigin":"a_future_origin","message":{"role":"user","content":"hello"}}"#,
                MessageOrigin::Person,
            ),
            (
                r#"{"type":"user","turnOrigin":{"unexpected":"shape"},"message":{"role":"user","content":"hello"}}"#,
                MessageOrigin::Person,
            ),
            (
                r#"{"type":"user","message":{"role":"user","content":"why does [Request interrupted by user] appear?"}}"#,
                MessageOrigin::Person,
            ),
            // Only user records have an origin other than the person.
            (
                r#"{"type":"assistant","isMeta":true,"turnOrigin":"sdk","message":{"role":"assistant","content":"done"}}"#,
                MessageOrigin::Person,
            ),
        ];
        for (line, expected) in cases {
            assert_eq!(claude(line), expected, "{line}");
        }
    }

    #[test]
    fn codex_messages_are_its_own_only_when_every_part_is_known_context() {
        let origin = |kinds: serde_json::Value| {
            serde_json::from_value::<Passthrough>(serde_json::json!({"content_item_kinds": kinds}))
                .unwrap()
                .origin()
        };
        for kinds in [
            serde_json::json!(["goal.internal_context"]),
            serde_json::json!(["agents_md.instructions", "environments.environment_context"]),
            serde_json::json!(["additional_content.codex_apps_open_page"]),
            serde_json::json!(["skills.selected_skill_instructions"]),
        ] {
            assert_eq!(origin(kinds.clone()), MessageOrigin::Harness, "{kinds}");
        }
        for kinds in [
            serde_json::json!(["user.text"]),
            serde_json::json!(["user.goal"]),
            serde_json::json!(["user.text", "user.image"]),
            serde_json::json!(["environments.environment_context", "user.text"]),
            serde_json::json!(["unknown"]),
            serde_json::json!([]),
        ] {
            assert_eq!(origin(kinds.clone()), MessageOrigin::Person, "{kinds}");
        }
        assert_eq!(Passthrough::default().origin(), MessageOrigin::Person);
    }
}
