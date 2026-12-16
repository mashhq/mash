//! Native document records shared by publication and Qdrant projection.
use crate::provider::Provider;
use serde::{Deserialize, Serialize};

/// Actual model input after source-specific context/title preparation. Identity
/// selects a cached point; the fingerprint determines whether its vector fits.
pub struct EmbeddingInput<'a> {
    pub provider: crate::provider::Provider,
    pub anchor: &'a str,
    pub text: &'a str,
}

impl EmbeddingInput<'_> {
    pub fn fingerprint(&self, generation: &str, dimensions: usize) -> String {
        let mut hash = blake3::Hasher::new();
        hash.update(b"mash-embedding-input\0");
        for value in [generation.as_bytes(), self.text.as_bytes()] {
            hash.update(&(value.len() as u64).to_le_bytes());
            hash.update(value);
        }
        hash.update(&(dimensions as u64).to_le_bytes());
        hash.finalize().to_hex().to_string()
    }
}

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct ChatRecord {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub delivery: Option<mash_model::provenance::ChatOrigin>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub enrichment: Option<crate::ingest::enrichment::Evidence>,
    pub id: String,
    pub provider: Provider,
    pub title: Option<String>,
    pub project: Option<String>,
    pub repository: Option<String>,
    pub created_at: Option<i64>,
    pub updated_at: Option<i64>,
    /// Set only when the agent marked the chat as a subagent it started.
    /// Older publishers never send it. No search document carries it, so
    /// views and their fingerprints leave it out.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub subagent: Option<crate::ingest::subagent::Subagent>,
    /// How the chat began. Analytics metadata like `subagent`: no search
    /// document or fingerprint depends on it.
    #[serde(
        default,
        skip_serializing_if = "mash_model::chat_start::ChatStart::is_unknown"
    )]
    pub started: mash_model::chat_start::ChatStart,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct MessageRecord {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source: Option<mash_model::provenance::MessageSource>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub attachments: Vec<crate::attachments::Metadata>,
    pub id: String,
    pub chat_id: String,
    pub ordinal: i64,
    #[serde(
        default,
        skip_serializing_if = "crate::message_context::MessageContext::is_linear"
    )]
    pub context: crate::message_context::MessageContext,
    pub role: crate::role::Role,
    pub content: String,
    pub projection: String,
    pub created_at: Option<i64>,
    pub generation: Option<String>,
    pub vector: Option<Vec<f64>>,
    #[serde(default, skip_serializing_if = "crate::tools::Activity::is_empty")]
    pub tools: crate::tools::Activity,
    /// Who put a user-role message into the chat. Analytics metadata: no
    /// search document or fingerprint depends on it.
    #[serde(
        default,
        skip_serializing_if = "mash_model::message_origin::MessageOrigin::is_person"
    )]
    pub origin: mash_model::message_origin::MessageOrigin,
}

/// Search dependencies only. Canonical content, attachments and tool activity
/// stay in canonical history and in the publication protocol, never in replay scratch data.
#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct SearchMessage {
    pub id: String,
    pub chat_id: String,
    pub ordinal: i64,
    pub context: crate::message_context::MessageContext,
    pub role: crate::role::Role,
    pub projection: String,
    pub created_at: Option<i64>,
    pub generation: Option<String>,
    pub vector: Option<Vec<f64>>,
}

impl From<MessageRecord> for SearchMessage {
    fn from(message: MessageRecord) -> Self {
        Self {
            id: message.id,
            chat_id: message.chat_id,
            ordinal: message.ordinal,
            context: message.context,
            role: message.role,
            projection: message.projection,
            created_at: message.created_at,
            generation: message.generation,
            vector: message.vector,
        }
    }
}

impl ChatRecord {
    /// Masks credentials in the descriptive fields; enrichment derived from a
    /// masked field is dropped with it.
    pub fn redact(&mut self, policy: crate::redaction::Policy) {
        if let Some(delivery) = &mut self.delivery {
            delivery.map_strings(|value| policy.text(value));
        }
        if !policy.enabled() {
            return;
        }
        let mut changed = false;
        for value in [&mut self.title, &mut self.project, &mut self.repository]
            .into_iter()
            .flatten()
        {
            let safe = crate::redaction::text(value);
            changed |= safe != *value;
            *value = safe;
        }
        if changed {
            self.enrichment = None;
        }
        // A label is the agent's task description, which can quote a person;
        // no enrichment derives from it.
        if let Some(label) = self
            .subagent
            .as_mut()
            .and_then(|marker| marker.label.as_mut())
        {
            *label = crate::redaction::text(label);
        }
    }

    /// A canonical subagent marker requires
    /// a parent other than the chat itself, and bounded descriptive text.
    pub fn validate_subagent(&self) -> Result<(), crate::AppError> {
        let Some(marker) = &self.subagent else {
            return Ok(());
        };
        if let Some(parent) = &marker.parent_chat_id {
            crate::shared::validation::valid_id(parent)?;
            if *parent == self.id {
                return Err(crate::AppError::usage("a chat cannot be its own parent"));
            }
        }
        let texts = [&marker.label, &marker.role, &marker.spawn_call_id];
        if texts.into_iter().flatten().any(|text| text.len() > 4096) {
            return Err(crate::AppError::usage("subagent marker text is too long"));
        }
        Ok(())
    }

    pub fn validate_enrichment(&self) -> Result<(), crate::AppError> {
        if let Some(evidence) = &self.enrichment {
            if !evidence.is_current()
                || !evidence.matches_metadata_values(
                    self.title.as_deref(),
                    self.project.as_deref(),
                    self.repository.as_deref(),
                    self.created_at,
                    self.updated_at,
                )
            {
                return Err(crate::AppError::usage(
                    "unsupported or invalid canonical enrichment evidence",
                ));
            }
            for origin in [&evidence.title, &evidence.project, &evidence.repository] {
                if let Some(crate::ingest::enrichment::Origin::FirstVisibleUserMessage {
                    message_id,
                    ..
                }) = origin
                {
                    crate::shared::validation::valid_id(message_id)?;
                }
            }
            if let Some(times) = &evidence.timestamps {
                for origin in [&times.created_at, &times.updated_at] {
                    if let Some(crate::ingest::enrichment::TimestampOrigin::MessageBoundary {
                        message_id,
                        ..
                    }) = origin
                    {
                        crate::shared::validation::valid_id(message_id)?;
                    }
                }
            }
        }
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Tombstone {
    pub provider: Provider,
    pub chat_id: String,
}
