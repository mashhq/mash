//! A bounded page of canonical dialogue, inside the caller's existing scope.
use super::{context::Context, lookups};
use crate::{
    AppError,
    analytics::{ChatRef, Provenance, QueryScope, ResultSet, Scalar},
    config::ResolvedConfig,
};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

const MAX_MESSAGES: u32 = 32;
const MAX_TEXT: usize = 8_000;
const SQL: &str = "SELECT source_id, chat_id, id, ordinal, role, \
    left(dialogue_text, 8001) AS dialogue_text, created_at, node \
    FROM messages WHERE has_dialogue \
    AND (role = 'assistant' OR (role = 'user' AND origin = 'person')) \
    AND ordinal > $after ORDER BY ordinal, id";

#[derive(Debug, Clone, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Read {
    pub chat: ChatRef,
    /// Continue after the ordinal returned by the preceding page; null starts a chat.
    pub after: Option<u32>,
    pub limit: u32,
}

impl Read {
    pub fn validate(&self) -> Result<(), AppError> {
        if self.limit == 0 || self.limit > MAX_MESSAGES {
            return Err(AppError::usage(
                "Read between one and 32 messages at a time.",
            ));
        }
        if [&self.chat.source_id, &self.chat.chat_id]
            .into_iter()
            .any(|id| id.trim().is_empty() || id.len() > 512)
        {
            return Err(AppError::usage(
                "Choose a source and chat returned by a lookup.",
            ));
        }
        Ok(())
    }
}

#[derive(Debug, Clone, Deserialize, Serialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
#[schemars(rename = "EvidenceDialogueRole")]
pub enum Role {
    User,
    Assistant,
}

#[derive(Debug, Clone, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(rename = "EvidenceDialogueMessage")]
pub struct Message {
    pub source_id: String,
    pub chat_id: String,
    pub message_id: String,
    pub node: Option<String>,
    pub ordinal: u32,
    pub role: Role,
    pub text: String,
    pub text_truncated: bool,
    pub at: Option<String>,
}

#[derive(Debug, Clone, Serialize, JsonSchema)]
#[schemars(rename = "EvidenceDialoguePage")]
pub struct Page {
    pub messages: Vec<Message>,
    /// Some only when another page exists. Does not recover clipped message text.
    pub next_after: Option<u32>,
    pub truncated: bool,
    pub provenance: Provenance,
    pub warnings: Vec<String>,
}

pub async fn read(
    configuration: &ResolvedConfig,
    nodes: Option<Vec<String>>,
    scope: QueryScope,
    request: Read,
) -> Result<Page, AppError> {
    request.validate()?;
    scope.validate()?;
    let context = Context::new(configuration, nodes, scope, "UTC".into());
    let selection = context.narrowed(Some(vec![request.chat.clone()]));
    let parameters = BTreeMap::from([(
        "after".into(),
        Scalar::Integer(request.after.map_or(-1, i64::from)),
    )]);
    let result = context
        .query(SQL.into(), parameters, Some(selection), request.limit + 1)
        .await?;
    page(result, request.limit, context.output)
}

fn page(
    result: ResultSet,
    limit: u32,
    masking: crate::redaction::Policy,
) -> Result<Page, AppError> {
    let more = result.truncated || result.rows.len() > limit as usize;
    let mut messages = Vec::new();
    for row in result.rows.iter().take(limit as usize) {
        let field = |name| lookups::text(&result, row, name);
        let required =
            |name| field(name).ok_or_else(|| AppError::internal("Incomplete dialogue result."));
        let ordinal = required("ordinal")?
            .parse::<u32>()
            .map_err(|_| AppError::internal("Invalid dialogue ordinal."))?;
        let role = match required("role")?.as_str() {
            "user" => Role::User,
            "assistant" => Role::Assistant,
            _ => return Err(AppError::internal("Unexpected dialogue role.")),
        };
        let raw = field("dialogue_text").unwrap_or_default();
        let text = masking.text(&raw);
        let text_truncated = raw.chars().count() > MAX_TEXT || text.chars().count() > MAX_TEXT;
        messages.push(Message {
            source_id: required("source_id")?,
            chat_id: required("chat_id")?,
            message_id: required("id")?,
            node: field("node"),
            ordinal,
            role,
            text: super::context::clip(&text, MAX_TEXT),
            text_truncated,
            at: field("created_at"),
        });
    }
    Ok(Page {
        next_after: more
            .then(|| messages.last().map(|message| message.ordinal))
            .flatten(),
        truncated: more || messages.iter().any(|message| message.text_truncated),
        messages,
        provenance: result.provenance,
        warnings: result.warnings,
    })
}

#[cfg(test)]
mod tests;
