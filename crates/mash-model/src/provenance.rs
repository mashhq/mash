//! Optional source facts recorded by an agent about its conversations.
use crate::AppError;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize, schemars::JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Conversation {
    Direct,
    Group,
    Channel,
    Thread,
}

/// A chat's delivery context, not a source to fetch or a project identity.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ChatOrigin {
    pub platform: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub conversation: Option<Conversation>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub workspace_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub channel_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub thread_id: Option<String>,
    /// An earlier chat explicitly continued by this one, never a subagent marker.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub continued_from: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Participant {
    pub id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
}

/// Facts about one message, only when that message's source supplied them.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct MessageSource {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub participant: Option<Participant>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source_message_id: Option<String>,
}

fn identifier(value: &str) -> Result<(), AppError> {
    if value.trim().is_empty() || value.len() > 256 || value.chars().any(char::is_control) {
        return Err(AppError::usage(
            "source identifiers need 1–256 bytes and no control characters",
        ));
    }
    Ok(())
}

impl ChatOrigin {
    pub fn map_strings(&mut self, mask: impl Fn(&str) -> String) {
        self.platform = mask(&self.platform);
        for value in [
            &mut self.workspace_id,
            &mut self.channel_id,
            &mut self.thread_id,
        ]
        .into_iter()
        .flatten()
        {
            *value = mask(value);
        }
        // The continuation names a canonical chat ID. Changing it would
        // break the link; chat IDs follow the same identity rules elsewhere.
    }

    pub fn validate(&self) -> Result<(), AppError> {
        identifier(&self.platform)?;
        for value in [&self.workspace_id, &self.channel_id, &self.thread_id]
            .into_iter()
            .flatten()
        {
            identifier(value)?;
        }
        if let Some(previous) = &self.continued_from
            && (previous.trim().is_empty()
                || previous.len() > 384
                || previous.chars().any(char::is_control))
        {
            return Err(AppError::usage("invalid continuation chat identifier"));
        }
        Ok(())
    }
}

impl MessageSource {
    pub fn map_strings(&mut self, mask: impl Fn(&str) -> String) {
        if let Some(id) = &mut self.source_message_id {
            *id = mask(id);
        }
        if let Some(participant) = &mut self.participant {
            participant.id = mask(&participant.id);
            if let Some(name) = &mut participant.name {
                *name = mask(name);
            }
        }
    }

    pub fn validate(&self) -> Result<(), AppError> {
        if self.participant.is_none() && self.source_message_id.is_none() {
            return Err(AppError::usage("message source has no recorded facts"));
        }
        if let Some(id) = &self.source_message_id {
            identifier(id)?;
        }
        if let Some(participant) = &self.participant {
            identifier(&participant.id)?;
            if participant
                .name
                .as_ref()
                .is_some_and(|name| name.len() > 4096 || name.contains('\0'))
            {
                return Err(AppError::usage(
                    "participant name exceeds its limit or contains NUL",
                ));
            }
        }
        Ok(())
    }
}
