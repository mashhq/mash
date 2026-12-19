//! Validate custom observations before they enter the native ingestion queue.
use crate::{
    AppError,
    attachments::Source,
    config::{InboxFormat, LegacyInbox},
};
use mash_ingest::{
    NormalizedMessage,
    connector::Chat,
    enrichment,
    inbox::{MessageValidation, format},
    ingestion,
    messages::Messages,
};

#[derive(Clone, Copy)]
pub(super) struct Identity<'a> {
    pub(super) exporter: &'a str,
    pub(super) legacy: Option<&'a LegacyInbox>,
}

impl Identity<'_> {
    pub(super) fn key(self, key: &str) -> String {
        let Some(inbox) = self.legacy else {
            return source_key(self.exporter, key);
        };
        let old = mash_ingest::inbox::sdk_source_identity(
            &inbox.root,
            self.exporter,
            key,
            inbox.format_for(key) == InboxFormat::AppendLog,
        );
        ingestion::Source::from_native(crate::provider::Provider::Custom, &old).key
    }

    pub(super) fn validate_chat(self, key: &str, chat: &str) -> Result<(), AppError> {
        if self.legacy.is_some() && format::namespaced(self.exporter, key) != chat {
            return Err(AppError::usage(
                "a migrating connector must use the original chat ID as its source key",
            ));
        }
        Ok(())
    }
}

pub(super) fn source_key(exporter: &str, key: &str) -> String {
    let mut hash = blake3::Hasher::new();
    hash.update(b"mash-custom-connector\0");
    hash.update(exporter.as_bytes());
    hash.update(b"\0");
    hash.update(key.as_bytes());
    hash.finalize().to_hex().to_string()
}

pub(super) struct Rows {
    exporter: String,
    validation: MessageValidation,
}

impl Rows {
    pub(super) fn new(exporter: &str) -> Self {
        Self {
            exporter: exporter.to_owned(),
            validation: MessageValidation::new(format::VERSION),
        }
    }

    pub(super) fn prepare(
        &mut self,
        chat: &str,
        row: &mut NormalizedMessage,
    ) -> Result<(), AppError> {
        format::identifier(chat)?;
        if row
            .attachments
            .iter()
            .any(|source| matches!(source, Source::File { .. } | Source::Retained { .. }))
        {
            return Err(AppError::usage(
                "custom connector attachments must supply bytes or external metadata",
            ));
        }
        self.validation.check(row)?;
        format::namespace_message(&self.exporter, chat, row);
        Ok(())
    }
}

pub(super) fn metadata(exporter: &str, chat: Chat, messages: &Messages) -> Result<Chat, AppError> {
    let header = format::Header {
        version: format::VERSION,
        exporter: exporter.to_owned(),
        chat: format::Chat {
            origin: chat.origin,
            id: chat.id,
            title: chat.title,
            project: chat.project,
            repository: chat.repository,
            created_at: chat.created_at,
            updated_at: chat.updated_at,
            subagent: chat.subagent,
        },
        coverage: format::Coverage::Complete,
    };
    header.validate(exporter)?;
    let mut chat = header.chat;
    if let Some(previous) = chat
        .origin
        .as_mut()
        .and_then(|origin| origin.continued_from.as_mut())
    {
        *previous = format::namespaced(exporter, previous);
    }
    if let Some(parent) = chat
        .subagent
        .as_mut()
        .and_then(|subagent| subagent.parent_chat_id.as_mut())
    {
        *parent = format::namespaced(exporter, parent);
    }
    let summary = messages.summary()?;
    let title = chat.title.or(summary.title);
    let created_at = chat.created_at.or(summary.created_at);
    let updated_at = chat.updated_at.or(summary.updated_at);
    let enrichment = enrichment::Evidence {
        version: enrichment::VERSION,
        title: title.as_ref().map(|_| enrichment::Origin::Unknown),
        project: chat.project.as_ref().map(|_| enrichment::Origin::Unknown),
        repository: chat
            .repository
            .as_ref()
            .map(|_| enrichment::Origin::Unknown),
        timestamps: Some(enrichment::Timestamps {
            created_at: created_at.map(|_| enrichment::TimestampOrigin::Unknown),
            updated_at: updated_at.map(|_| enrichment::TimestampOrigin::Unknown),
        }),
    };
    Ok(Chat {
        id: format::namespaced(exporter, &chat.id),
        title,
        project: chat.project,
        repository: chat.repository,
        created_at,
        updated_at,
        subagent: chat.subagent,
        origin: chat.origin,
        source_session: None,
        main_project: None,
        enrichment: Some(enrichment),
        lineage: mash_ingest::claude::Lineage::new(),
        ssh_copy: false,
        started: mash_model::chat_start::ChatStart::default(),
    })
}
