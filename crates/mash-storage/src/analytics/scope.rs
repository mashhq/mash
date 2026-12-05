//! Canonical SQL snapshot scope. Every role is retained, including tool records.
use super::{AppError, Chat, ChatRef, Selection, TurnRef};
use serde::{Deserialize, Serialize};

#[expect(
    clippy::trivially_copy_pass_by_ref,
    reason = "Serde skip predicates receive references"
)]
pub(super) fn is_zero(value: &u64) -> bool {
    *value == 0
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct SnapshotScope {
    pub chats: Option<Vec<ChatRef>>,
    pub turns: Option<Vec<TurnRef>>,
    /// Inclusive UTC epoch milliseconds. Undated messages are excluded when bounded.
    pub start: Option<i64>,
    /// Exclusive UTC epoch milliseconds.
    pub end: Option<i64>,
    pub projects: Option<Vec<String>>,
    pub agents: Option<Vec<crate::provider::Provider>>,
    pub sources: Option<Vec<String>>,
    pub exclude_subagents: bool,
}

impl SnapshotScope {
    fn selection(&self) -> Selection {
        Selection {
            chats: self.chats.clone(),
            turns: self.turns.clone(),
            start: self.start,
            end: self.end,
            projects: self.projects.clone(),
            agents: self.agents.clone(),
            sources: self.sources.clone(),
            ..Selection::default()
        }
    }

    pub fn validate(&self) -> Result<(), AppError> {
        self.selection().validate()
    }

    pub(super) fn resolved(&self, chats: &[Chat]) -> Self {
        let mut scope = self.clone();
        scope.chats = self.selection().for_metadata(chats).chats;
        let subagents: std::collections::HashSet<_> = chats
            .iter()
            .filter(|chat| chat.is_subagent)
            .map(|chat| chat.id.as_str())
            .collect();
        if self.exclude_subagents
            && let Some(references) = scope.chats.as_mut()
        {
            references.retain(|reference| !subagents.contains(reference.chat_id.as_str()));
        }
        scope
    }
}

pub(super) fn restrict_metadata(snapshot: &mut super::Snapshot) {
    let messages: std::collections::HashSet<_> = snapshot
        .messages
        .iter()
        .map(|message| message.id.as_str())
        .collect();
    let chats: std::collections::HashSet<_> = snapshot
        .messages
        .iter()
        .map(|message| message.chat_id.as_str())
        .collect();
    let turns: std::collections::HashSet<_> = snapshot
        .messages
        .iter()
        .filter_map(|message| message.turn_id.as_deref())
        .collect();
    snapshot
        .chats
        .retain(|chat| chats.contains(chat.id.as_str()));
    snapshot
        .turns
        .retain(|turn| turns.contains(turn.id.as_str()));
    snapshot
        .evidence
        .retain(|evidence| messages.contains(evidence.message_id.as_str()));
    let records: std::collections::HashSet<_> = snapshot
        .evidence
        .iter()
        .map(|evidence| evidence.record_id.as_str())
        .collect();
    snapshot
        .memories
        .retain(|memory| records.contains(memory.id.as_str()));
}

pub(super) fn messages_sql() -> String {
    format!(
        "SELECT m.id,m.chat_id,m.turn_id,m.ordinal,m.role,
 m.content,m.created_at,m.search_projection,m.metadata,m.context_parent,
 (SELECT provider FROM chats WHERE id=m.chat_id)
 {MESSAGE_SCOPE}"
    )
}

pub(super) const MESSAGE_SCOPE: &str = "FROM json_each(?1,'$.chats') selected CROSS JOIN messages m
 ON m.chat_id=selected.value->>'$.chat_id'
 WHERE NOT EXISTS (SELECT 1 FROM tombstones t WHERE t.chat_id=m.chat_id)
 AND (json_extract(?1,'$.turns') IS NULL OR (m.chat_id,m.turn_id) IN
   (SELECT value->>'$.chat_id',value->>'$.turn_id' FROM json_each(?1,'$.turns') WHERE value->>'$.source_id'=?2))
 AND (json_extract(?1,'$.start') IS NULL OR m.created_at>=json_extract(?1,'$.start'))
 AND (json_extract(?1,'$.end') IS NULL OR m.created_at<json_extract(?1,'$.end'))
 ORDER BY m.id";
