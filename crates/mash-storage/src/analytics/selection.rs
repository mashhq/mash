//! Typed pushdown for Themes. Metadata remains available for identity validation.
use super::{AppError, Chat};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Default, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct Selection {
    pub text: Text,
    pub chats: Option<Vec<ChatRef>>,
    pub turns: Option<Vec<TurnRef>>,
    /// Inclusive UTC epoch milliseconds. Unknown dates remain for exclusion counts.
    pub start: Option<i64>,
    /// Exclusive UTC epoch milliseconds.
    pub end: Option<i64>,
    pub projects: Option<Vec<String>>,
    pub agents: Option<Vec<crate::provider::Provider>>,
    pub sources: Option<Vec<String>>,
}

#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Text {
    #[default]
    User,
    Dialogue,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ChatRef {
    pub source_id: String,
    pub chat_id: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct TurnRef {
    pub source_id: String,
    pub chat_id: String,
    pub turn_id: String,
}

impl Selection {
    pub fn validate(&self) -> Result<(), AppError> {
        if self.chats.is_some() && self.turns.is_some() {
            return Err(AppError::usage("select chats or turns, not both"));
        }
        if self
            .start
            .zip(self.end)
            .is_some_and(|(start, end)| start >= end)
        {
            return Err(AppError::usage("analysis start must precede its end"));
        }
        let encoded = serde_json::to_vec(self)
            .map_err(|error| AppError::usage(format!("invalid analysis selection: {error}")))?;
        if encoded.len() > 60 * 1024 {
            return Err(AppError::usage("analysis selection exceeds 60 KiB"));
        }
        Ok(())
    }

    pub(super) fn for_metadata(&self, chats: &[Chat]) -> Self {
        let mut selected = self.clone();
        // Resolve masked labels and source-qualified identities before reading
        // bodies. The SQL can then seek through the existing chat index.
        selected.chats = Some(
            chats
                .iter()
                .filter(|chat| {
                    self.projects.as_ref().is_none_or(|projects| {
                        chat.project
                            .as_ref()
                            .is_some_and(|project| projects.contains(project))
                    })
                })
                .filter(|chat| {
                    self.sources
                        .as_ref()
                        .is_none_or(|sources| sources.contains(&chat.source_id))
                })
                .filter(|chat| {
                    self.agents
                        .as_ref()
                        .is_none_or(|agents| agents.contains(&chat.agent))
                })
                .filter(|chat| {
                    self.chats.as_ref().is_none_or(|references| {
                        references.iter().any(|reference| {
                            reference.source_id == chat.source_id && reference.chat_id == chat.id
                        })
                    })
                })
                .filter(|chat| {
                    self.turns.as_ref().is_none_or(|references| {
                        references.iter().any(|reference| {
                            reference.source_id == chat.source_id && reference.chat_id == chat.id
                        })
                    })
                })
                .map(|chat| ChatRef {
                    source_id: chat.source_id.clone(),
                    chat_id: chat.id.clone(),
                })
                .collect(),
        );
        selected.projects = None;
        selected
    }
}

// Every value comes from bound JSON. Unknown dates are retained so Python can
// report their exclusion, and metadata validates references before modelling.
pub(super) const MESSAGES: &str = "SELECT m.id,m.chat_id,m.turn_id,m.ordinal,m.role,
 COALESCE(m.search_projection,m.content),m.created_at,NULL,m.metadata,m.context_parent,
 (SELECT provider FROM chats WHERE id=m.chat_id)
 FROM json_each(?1,'$.chats') selected CROSS JOIN messages m
 ON m.chat_id=selected.value->>'$.chat_id'
 WHERE NOT EXISTS (SELECT 1 FROM tombstones t WHERE t.chat_id=m.chat_id)
 AND (m.role='user' OR (json_extract(?1,'$.text')='dialogue' AND m.role='assistant'))
 AND COALESCE(m.search_projection,m.content)<>''
 AND (json_extract(?1,'$.turns') IS NULL OR (m.chat_id,m.turn_id) IN
   (SELECT value->>'$.chat_id',value->>'$.turn_id' FROM json_each(?1,'$.turns') WHERE value->>'$.source_id'=?2))
 AND (m.created_at IS NULL OR json_extract(?1,'$.start') IS NULL OR m.created_at>=json_extract(?1,'$.start'))
 AND (m.created_at IS NULL OR json_extract(?1,'$.end') IS NULL OR m.created_at<json_extract(?1,'$.end'))
 ORDER BY m.id";
