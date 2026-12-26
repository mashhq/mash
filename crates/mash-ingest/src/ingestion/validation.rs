use super::{
    Command, MAX_CHUNK_LINEAGE, MAX_CHUNK_MESSAGES, MAX_COMMAND_BYTES, MAX_SOURCE_MESSAGES, Upload,
    VERSION,
};
use crate::AppError;

impl Upload {
    pub fn new(instance: String, sequence: u64, command: Command) -> Result<Self, AppError> {
        let bytes = serde_json::to_vec(&command)
            .map_err(|_| AppError::internal("could not encode ingestion command"))?;
        let upload = Self {
            version: VERSION,
            instance,
            sequence,
            digest: blake3::hash(&bytes).to_hex().to_string(),
            command,
        };
        upload.validate()?;
        Ok(upload)
    }

    /// Validate before staging and again when recovering a client queue file.
    pub fn validate(&self) -> Result<(), AppError> {
        if self.version != VERSION || self.sequence == 0 {
            return Err(AppError::usage("unsupported upload version or sequence"));
        }
        identifier(&self.instance)?;
        digest(&self.digest)?;
        let bytes = serde_json::to_vec(&self.command)
            .map_err(|_| AppError::internal("could not encode ingestion command"))?;
        if bytes.len() > MAX_COMMAND_BYTES {
            return Err(AppError::usage("ingestion command exceeds the byte limit"));
        }
        if blake3::hash(&bytes).to_hex().as_str() != self.digest {
            return Err(AppError::usage("ingestion command digest does not match"));
        }
        self.command.validate()
    }

    /// A response to another operation must never advance a local checkpoint.
    pub fn verify_receipt(&self, receipt: &super::Receipt) -> Result<(), AppError> {
        if let super::Outcome::Rejected { message } = &receipt.outcome
            && (!matches!(self.command, Command::CommitSource { .. })
                || message.is_empty()
                || message.len() > 4096)
        {
            return Err(AppError::usage("invalid ingestion rejection receipt"));
        }
        if receipt.instance != self.instance
            || receipt.sequence != self.sequence
            || receipt.digest != self.digest
        {
            return Err(AppError::usage(
                "ingestion receipt does not match the pending upload",
            ));
        }
        Ok(())
    }
}

impl Command {
    fn validate(&self) -> Result<(), AppError> {
        match self {
            Self::StartScan { .. } => self.validate_start(),
            Self::BeginSource {
                scan,
                attempt,
                source,
                stamp,
                chat,
                base,
            } => {
                identifier(scan)?;
                identifier(attempt)?;
                source.validate()?;
                stamp.validate(source.provider)?;
                base.as_ref().map_or(Ok(()), super::Base::validate)?;
                chat.validate(source.provider)
            }
            Self::AppendMessages {
                attempt,
                offset,
                messages,
            } => {
                identifier(attempt)?;
                message_chunk(*offset, messages)
            }
            Self::AppendAttachment {
                attempt,
                metadata,
                data,
            } => {
                identifier(attempt)?;
                attachment(metadata, data)
            }
            Self::AppendLineage { attempt, parents } => {
                identifier(attempt)?;
                if parents.is_empty() || parents.len() > MAX_CHUNK_LINEAGE {
                    return Err(AppError::usage("invalid ingestion lineage chunk size"));
                }
                for (id, parent) in parents {
                    identifier(id)?;
                    if let Some(parent) = parent {
                        identifier(parent)?;
                        if id == parent {
                            return Err(AppError::usage("a message cannot be its own parent"));
                        }
                    }
                }
                Ok(())
            }
            Self::CommitSource { attempt, messages } => {
                identifier(attempt)?;
                if *messages > MAX_SOURCE_MESSAGES {
                    return Err(AppError::usage("source exceeds the message limit"));
                }
                Ok(())
            }
            Self::AbortSource { attempt } => identifier(attempt),
            Self::ObserveSource {
                scan,
                source,
                stamp,
            }
            | Self::RejectSource {
                scan,
                source,
                stamp,
            }
            | Self::RemoveSource {
                scan,
                source,
                stamp,
            } => {
                identifier(scan)?;
                source.validate()?;
                stamp.validate(source.provider)
            }
            Self::ObserveSources { scan, sources } => {
                identifier(scan)?;
                observations(sources)
            }
            Self::FinishScan { scan, .. } => identifier(scan),
        }
    }
}

fn message_chunk(offset: u64, messages: &[crate::NormalizedMessage]) -> Result<(), AppError> {
    if messages.is_empty()
        || messages.len() > MAX_CHUNK_MESSAGES
        || offset.saturating_add(messages.len() as u64) > MAX_SOURCE_MESSAGES
    {
        return Err(AppError::usage("invalid ingestion message chunk bounds"));
    }
    let mut ids = std::collections::BTreeSet::new();
    for message in messages {
        identifier(&message.id)?;
        if !ids.insert(&message.id) || message.ordinal < 0 || !message.context.valid(&message.id) {
            return Err(AppError::usage(
                "invalid ingestion message identity or ancestry",
            ));
        }
        let metadata = message
            .attachments
            .iter()
            .map(|source| match source {
                crate::attachments::Source::Retained { metadata } => Ok(metadata.clone()),
                _ => Err(AppError::usage(
                    "ingestion attachments must contain canonical metadata",
                )),
            })
            .collect::<Result<Vec<_>, _>>()?;
        crate::attachments::validate_metadata(&metadata)?;
    }
    Ok(())
}

fn attachment(metadata: &crate::attachments::Metadata, data: &str) -> Result<(), AppError> {
    use base64::Engine;
    crate::attachments::validate_metadata(std::slice::from_ref(metadata))?;
    if data.len() > crate::attachments::MAX_BYTES.div_ceil(3) * 4 {
        return Err(AppError::usage(
            "ingestion attachment exceeds the byte limit",
        ));
    }
    let bytes = base64::engine::general_purpose::STANDARD
        .decode(data)
        .map_err(|_| AppError::usage("invalid ingestion attachment encoding"))?;
    if metadata.availability != crate::attachments::Availability::Retained
        || metadata.bytes != Some(bytes.len() as u64)
        || metadata.digest.as_deref() != Some(blake3::hash(&bytes).to_hex().as_str())
    {
        return Err(AppError::usage("ingestion attachment integrity mismatch"));
    }
    if let Ok(text) = std::str::from_utf8(&bytes)
        && crate::redaction::text(text) != text
    {
        return Err(AppError::usage("ingestion attachment text must be masked"));
    }
    Ok(())
}

impl super::Source {
    fn validate(&self) -> Result<(), AppError> {
        digest(&self.key)
    }
}

impl super::Base {
    fn validate(&self) -> Result<(), AppError> {
        digest(&self.chain)?;
        if let Some(lineage) = &self.lineage {
            digest(lineage)?;
        }
        if self.messages == 0 || self.messages > MAX_SOURCE_MESSAGES {
            return Err(AppError::usage("invalid ingestion source base"));
        }
        Ok(())
    }
}

impl super::Stamp {
    /// A stamp of `provider`'s source, read under its current interpretation.
    fn validate(&self, provider: crate::provider::Provider) -> Result<(), AppError> {
        interpretation(provider, self.interpretation_version)?;
        if self.fingerprint.len() > 4096 || self.modified_ns < 0 {
            return Err(AppError::usage("invalid ingestion source stamp"));
        }
        Ok(())
    }
}

impl super::Chat {
    fn validate(&self, provider: crate::provider::Provider) -> Result<(), AppError> {
        identifier(&self.id)?;
        if let Some(session) = &self.source_session {
            identifier(session)?;
        }
        if !self.enrichment.is_current_for(provider)
            || !self.enrichment.matches_metadata_values(
                self.title.as_deref(),
                self.project.as_deref(),
                self.repository.as_deref(),
                self.created_at,
                self.updated_at,
            )
        {
            return Err(AppError::usage("invalid ingestion metadata evidence"));
        }
        if !self.started.is_valid() {
            return Err(AppError::usage("invalid ingestion chat start"));
        }
        if self
            .main_project
            .as_deref()
            .is_some_and(|folder| mash_model::project::folder(folder).is_none())
        {
            return Err(AppError::usage("invalid ingestion main checkout"));
        }
        if let Some(parent) = self
            .subagent
            .as_ref()
            .and_then(|subagent| subagent.parent_chat_id.as_ref())
        {
            identifier(parent)?;
            if parent == &self.id {
                return Err(AppError::usage("a chat cannot be its own parent"));
            }
        }
        Ok(())
    }
}

/// A bounded batch that names each source once, each at its own agent's
/// current interpretation.
fn observations(sources: &[super::Observation]) -> Result<(), AppError> {
    if sources.is_empty() || sources.len() > super::MAX_OBSERVATIONS {
        return Err(AppError::usage("invalid ingestion observation batch size"));
    }
    let mut keys = std::collections::BTreeSet::new();
    for observed in sources {
        observed.source.validate()?;
        observed.stamp.validate(observed.source.provider)?;
        if !keys.insert(&observed.source.key) {
            return Err(AppError::usage("an observation batch names a source twice"));
        }
    }
    Ok(())
}

/// Each agent's sources are read under that agent's own version, and only
/// the current one is taken.
fn interpretation(provider: crate::provider::Provider, version: u32) -> Result<(), AppError> {
    if version != crate::certificate::interpretation_version(provider) {
        return Err(AppError::usage(
            "unsupported ingestion interpretation version",
        ));
    }
    Ok(())
}

fn identifier(value: &str) -> Result<(), AppError> {
    if value.is_empty() || value.len() > 1024 || value.chars().any(char::is_control) {
        return Err(AppError::usage("invalid ingestion identifier"));
    }
    Ok(())
}

fn digest(value: &str) -> Result<(), AppError> {
    if value.len() != 64
        || !value
            .bytes()
            .all(|byte| byte.is_ascii_hexdigit() && !byte.is_ascii_uppercase())
    {
        return Err(AppError::usage("invalid ingestion digest"));
    }
    Ok(())
}

impl Command {
    fn validate_start(&self) -> Result<(), AppError> {
        let Self::StartScan {
            scan,
            provider,
            interpretation_version,
            authoritative,
            selection,
            ..
        } = self
        else {
            return Ok(());
        };
        identifier(scan)?;
        // A scan of named sessions reads only the files it names, so nothing
        // it did not read may count as gone.
        if *authoritative && *selection == super::Selection::Sessions {
            return Err(AppError::usage(
                "a scan of named sessions cannot be authoritative",
            ));
        }
        interpretation(*provider, *interpretation_version)
    }
}
