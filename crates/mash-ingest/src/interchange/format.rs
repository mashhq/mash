//! The Rust-owned contract used by the inbox reader and the Python connector tests.
use crate::{AppError, NormalizedMessage, subagent::Subagent};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

pub const VERSION: u32 = 2;
pub const MAX_EXPORTERS: usize = 128;
pub const MAX_CHATS: usize = 10_000;
pub const MAX_BYTES: u64 = 256 * 1024 * 1024;
pub const MAX_MESSAGES: usize = 100_000;

/// Metadata describes this exporter's chat, before Mash namespaces its IDs.
/// Times, like normalized message times, are Unix milliseconds.
#[derive(Clone, Debug, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Chat {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub origin: Option<mash_model::provenance::ChatOrigin>,
    #[schemars(length(min = 1, max = 256))]
    pub id: String,
    pub title: Option<String>,
    pub project: Option<String>,
    pub repository: Option<String>,
    pub created_at: Option<i64>,
    pub updated_at: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub subagent: Option<Subagent>,
}

/// Incomplete histories are refused without replacing an earlier good copy.
/// An exporter must not label a truncated or failed read as complete.
#[derive(Clone, Copy, Debug, Serialize, Deserialize, JsonSchema, PartialEq, Eq)]
#[serde(rename_all = "kebab-case")]
pub enum Coverage {
    Complete,
    Incomplete,
}

#[derive(Clone, Debug, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Header {
    #[schemars(range(min = 1, max = 2))]
    pub version: u32,
    /// Must match the inbox directory, so an exporter cannot claim another's chats.
    #[schemars(length(min = 1, max = 64), regex(pattern = "^[a-z0-9][a-z0-9_-]*$"))]
    pub exporter: String,
    pub chat: Chat,
    pub coverage: Coverage,
}

/// A complete JSON file, atomically replaced by its exporter.
#[derive(Clone, Debug, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Snapshot {
    pub header: Header,
    #[schemars(length(max = 100_000))]
    pub messages: Vec<NormalizedMessage>,
}

/// Append files start with a header. A commit publishes the preceding
/// messages as one complete prefix; an interrupted suffix is not published.
/// The count is the total, not the size of the latest append. Messages are
/// append-only; corrections use an atomically replaced snapshot or new log.
#[derive(Clone, Debug, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "kebab-case", deny_unknown_fields)]
pub enum Record {
    Header(Box<Header>),
    Message {
        message: Box<NormalizedMessage>,
    },
    Commit {
        #[schemars(range(max = 100_000))]
        messages: u64,
    },
}

pub use mash_model::provider::valid_exporter;

pub fn identifier(value: &str) -> Result<(), AppError> {
    if value.trim().is_empty() || value.len() > 256 || value.contains(char::is_control) {
        return Err(AppError::usage(
            "inbox identifiers must have 1–256 bytes and no control characters",
        ));
    }
    Ok(())
}

impl Header {
    pub fn validate(&self, exporter: &str) -> Result<(), AppError> {
        if !(1..=VERSION).contains(&self.version) {
            return Err(AppError::usage("unsupported inbox format version"));
        }
        if self.version == 1 && self.chat.origin.is_some() {
            return Err(AppError::usage("chat origin needs inbox format version 2"));
        }
        if !valid_exporter(&self.exporter) || self.exporter != exporter {
            return Err(AppError::usage(
                "inbox exporter does not match its directory",
            ));
        }
        identifier(&self.chat.id)?;
        if let Some(origin) = &self.chat.origin {
            origin.validate()?;
            if let Some(previous) = &origin.continued_from {
                identifier(previous)?;
            }
            if origin.continued_from.as_deref() == Some(&self.chat.id) {
                return Err(AppError::usage("an inbox chat cannot continue itself"));
            }
        }
        for value in [&self.chat.title, &self.chat.project, &self.chat.repository]
            .into_iter()
            .flatten()
        {
            if value.len() > 4096 || value.contains('\0') {
                return Err(AppError::usage(
                    "inbox chat metadata exceeds its limit or contains NUL",
                ));
            }
        }
        if self.coverage != Coverage::Complete {
            return Err(AppError::usage(
                "inbox history is incomplete; the earlier chat is retained",
            ));
        }
        if let Some(parent) = self
            .chat
            .subagent
            .as_ref()
            .and_then(|subagent| subagent.parent_chat_id.as_ref())
        {
            identifier(parent)?;
            if parent == &self.chat.id {
                return Err(AppError::usage("an inbox chat cannot be its own parent"));
            }
        }
        Ok(())
    }
}

/// IDs never depend on display order or message text. Prefixing both chat
/// and message identities prevents different exporters from colliding.
pub fn namespaced(exporter: &str, id: &str) -> String {
    format!("custom:{exporter}:{id}")
}

/// Message keys are unique across chats on a machine, even when every
/// exporter starts numbering each conversation's source messages at one.
pub fn message_id(exporter: &str, chat: &str, id: &str) -> String {
    crate::parsers::stable_id("message", &["custom", exporter, chat, id])
}

pub fn namespace_message(exporter: &str, chat: &str, message: &mut NormalizedMessage) {
    message.id = message_id(exporter, chat, &message.id);
    if let crate::message_context::MessageContext::Parent { id } = &mut message.context {
        *id = message_id(exporter, chat, id);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn inbox_contract_schemas_are_current() {
        let directory = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../connector-sdk/src/mash/connector/schemas");
        for (name, schema) in [
            ("snapshot", schemars::schema_for!(Snapshot)),
            ("record", schemars::schema_for!(Record)),
        ] {
            let path = directory.join(format!("{name}.json"));
            let text = format!("{}\n", serde_json::to_string_pretty(&schema).unwrap());
            if std::env::var_os("MASH_WRITE_EXPORTER_SCHEMA").is_some() {
                std::fs::create_dir_all(&directory).unwrap();
                std::fs::write(&path, &text).unwrap();
            }
            assert_eq!(std::fs::read_to_string(path).unwrap(), text);
        }
    }
}
