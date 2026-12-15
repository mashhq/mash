//! A message the person sent while Claude Code was working.
//!
//! Claude Code queues a message typed during a turn (`queue-operation`
//! records: `enqueue`, then `dequeue` or `remove`). One it takes at the
//! turn's end is written as an ordinary user record. One it delivers inside
//! the running turn, beside a tool result, is written only as an `attachment`
//! record of type `queued_command`, with the record's own `uuid` and
//! `parentUuid` at the place it reached the agent, and its queue entry is
//! removed as `absorbed_mid_turn`. A message the person took back or cleared
//! before delivery has no such record, so the attachment alone says the
//! person's words were delivered; the queue operations add nothing to it.
//!
//! Attachments carry many kinds of the agent's own context, and other
//! sessions' messages and task notifications are queued the same way. Only an
//! attachment whose own `origin.kind` is `human` is the person's.
use super::origin::{Origin, OriginKind};
use super::{Content, Kind, Record};
use serde::Deserialize;

/// A record's `attachment`. Any other shape, including a queued command in
/// a shape not known here, is accepted and ignored, so the field never
/// rejects the record that carries it.
#[derive(Deserialize)]
#[serde(untagged)]
pub enum Attachment {
    Queued(Box<Queued>),
    Other(serde::de::IgnoredAny),
}

#[derive(Deserialize)]
pub struct Queued {
    #[serde(rename = "type")]
    _kind: QueuedCommand,
    prompt: Content,
    #[serde(default)]
    origin: Option<Origin>,
    /// Claude Code generated the text itself.
    #[serde(rename = "isMeta", default)]
    is_meta: Option<bool>,
}

/// The one attachment type [`Queued`] reads.
#[derive(Deserialize)]
#[serde(rename_all = "snake_case")]
enum QueuedCommand {
    QueuedCommand,
}

impl Record {
    /// What the person sent while the agent was working, delivered inside
    /// its turn: the prompt of a `queued_command` attachment of theirs.
    pub fn queued_by_person(&self) -> Option<&Content> {
        if self.kind != Kind::Attachment {
            return None;
        }
        let Some(Attachment::Queued(queued)) = &self.attachment else {
            return None;
        };
        let human = matches!(
            queued.origin,
            Some(Origin::Known {
                kind: Some(OriginKind::Human)
            })
        );
        (human && queued.is_meta != Some(true)).then_some(&queued.prompt)
    }
}

#[cfg(test)]
mod tests {
    use super::super::Record;

    fn prompt(line: &str) -> Option<String> {
        let record: Record = serde_json::from_str(line).unwrap();
        let prompt = record.queued_by_person().and_then(super::Content::flatten);
        // Theirs, so never reattributed in a subagent's transcript.
        if record.kind == super::Kind::Attachment {
            assert_eq!(record.says_person(), prompt.is_some(), "{line}");
        }
        prompt
    }

    #[test]
    fn only_the_persons_queued_commands_are_their_messages() {
        let person = [
            r#"{"type":"attachment","uuid":"a","attachment":{"type":"queued_command","prompt":"also check the logs","commandMode":"prompt","origin":{"kind":"human"},"source_uuid":"s","delivery_id":"d","humanTurn":true}}"#,
            r#"{"type":"attachment","uuid":"a","attachment":{"type":"queued_command","prompt":[{"type":"text","text":"also check the logs"}],"origin":{"kind":"human"}}}"#,
        ];
        for line in person {
            assert_eq!(
                prompt(line).as_deref(),
                Some("also check the logs"),
                "{line}"
            );
        }
        let other = [
            // Background tasks, other sessions and coordinators queue too.
            r#"{"type":"attachment","attachment":{"type":"queued_command","prompt":"<task-notification>done</task-notification>","commandMode":"task-notification","origin":{"kind":"task-notification","producer":"session-task"}}}"#,
            r#"{"type":"attachment","attachment":{"type":"queued_command","prompt":"<cross-session-message>hi</cross-session-message>","commandMode":"prompt","isMeta":true,"origin":{"kind":"peer","from":"uds:/run/x"}}}"#,
            r#"{"type":"attachment","attachment":{"type":"queued_command","prompt":"<agent-message>hi</agent-message>","origin":{"kind":"coordinator"}}}"#,
            // Nothing says who sent it.
            r#"{"type":"attachment","attachment":{"type":"queued_command","prompt":"<ci-monitor-event>red</ci-monitor-event>","commandMode":"prompt"}}"#,
            r#"{"type":"attachment","attachment":{"type":"queued_command","prompt":"generated","isMeta":true,"origin":{"kind":"human"}}}"#,
            // Other attachments, and the same fields on another record type.
            r#"{"type":"attachment","attachment":{"type":"file","content":"fn main() {}","filename":"main.rs"}}"#,
            r#"{"type":"user","attachment":{"type":"queued_command","prompt":"x","origin":{"kind":"human"}},"message":{"role":"user","content":"x"}}"#,
        ];
        for line in other {
            assert_eq!(prompt(line), None, "{line}");
        }
    }

    #[test]
    fn unknown_attachment_shapes_never_reject_the_record() {
        for line in [
            r#"{"type":"attachment","attachment":"text"}"#,
            r#"{"type":"attachment","attachment":null}"#,
            r#"{"type":"attachment","attachment":{"type":7}}"#,
            r#"{"type":"attachment","attachment":{"type":"queued_command","prompt":3,"origin":{"kind":"human"}}}"#,
            r#"{"type":"attachment","attachment":{"type":"queued_command","prompt":"x","isMeta":"yes","origin":{"kind":"human"}}}"#,
            r#"{"type":"attachment","attachment":{"type":"a_future_kind","prompt":{"nested":[1]}}}"#,
        ] {
            assert_eq!(prompt(line), None, "{line}");
        }
    }
}
