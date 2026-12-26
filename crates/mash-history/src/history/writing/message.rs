//! One message row and its payload: the values written and their digest.
use super::super::database;
use super::super::value::{JsonText, analytical, analytical_json, contains_nul};
use crate::shared::protocol::MessageRecord;
use crate::{AppError, shared::server::Identity};
use serde::Serialize;
use sqlx::{PgConnection, types::Json};

mod batch;
pub(super) use batch::Batch;
#[cfg(test)]
pub(super) use batch::MAX_ROWS;

const INSERT: &str = include_str!("../writing_message.sql");

/// Every value a message row and its payload are written with, but the
/// ordinal, which a reordered chat changes without changing the message.
#[derive(Serialize)]
pub(super) struct Row<'a> {
    #[serde(skip)]
    message: &'a MessageRecord,
    chat_id: &'a str,
    id: &'a str,
    role: &'a str,
    context_parent: Option<&'a str>,
    content: &'a str,
    projection: Option<&'a str>,
    created_at: Option<i64>,
    tools: &'a crate::tools::Activity,
    attachments: &'a [crate::attachments::Metadata],
    display_content: Option<&'a str>,
    display_projection: Option<&'a str>,
    display_tools: &'a serde_json::Value,
    display_attachments: &'a serde_json::Value,
    content_fingerprint: &'a str,
    analytical_nul: bool,
    origin: &'a str,
    source: &'a Option<mash_model::provenance::MessageSource>,
    dialogue_characters: i64,
    has_dialogue: bool,
}

pub(in crate::history) struct PreparedMessage {
    display_content: String,
    display_projection: String,
    display_tools: serde_json::Value,
    display_attachments: serde_json::Value,
    content_fingerprint: String,
    analytical_nul: bool,
    dialogue_characters: i64,
    has_dialogue: bool,
}

impl PreparedMessage {
    pub(in crate::history) fn new(
        chat_id: &str,
        chat_has_nul: bool,
        message: &MessageRecord,
    ) -> Result<Self, AppError> {
        let policy = crate::redaction::Policy::ON;
        if message.chat_id != chat_id {
            return Err(AppError::usage("message belongs to a different chat"));
        }
        crate::shared::validation::valid_id(&message.id)?;
        crate::attachments::validate_metadata(&message.attachments)?;
        if let Some(source) = &message.source {
            source.validate()?;
        }
        message.tools.validate()?;
        if message.ordinal < 0 || !message.context.valid(&message.id) {
            return Err(AppError::usage("invalid message identity or ordinal"));
        }
        if !message.origin.is_person() && message.role != crate::role::Role::User {
            return Err(AppError::usage(
                "only a user-role message can have an origin other than the person",
            ));
        }
        let mut display_tools = message.tools.clone();
        policy.tools(&mut display_tools);
        let mut display_attachments = message.attachments.clone();
        policy.attachments(&mut display_attachments);
        let (display_content, display_projection) =
            policy.text_and_projection(&message.content, &message.projection);
        let display_content = analytical(&display_content);
        let display_projection = analytical(&display_projection);
        let dialogue_characters = i64::try_from(display_projection.chars().count())
            .map_err(|_| AppError::usage("message dialogue exceeds the supported size"))?;
        // PostgreSQL btrim(text) trims only ASCII spaces by default.
        let has_dialogue = !display_projection.trim_matches(' ').is_empty();
        Ok(Self {
            display_content,
            display_projection,
            display_tools: analytical_json(&display_tools)?,
            display_attachments: analytical_json(&display_attachments)?,
            content_fingerprint: blake3::hash(message.content.as_bytes())
                .to_hex()
                .to_string(),
            analytical_nul: chat_has_nul
                || message.content.contains('\0')
                || message.projection.contains('\0')
                || contains_nul(&message.tools)?
                || contains_nul(&message.attachments)?,
            dialogue_characters,
            has_dialogue,
        })
    }

    pub(super) fn row<'a>(&'a self, message: &'a MessageRecord) -> Row<'a> {
        Row {
            message,
            chat_id: &message.chat_id,
            id: &message.id,
            role: message.role.as_str(),
            context_parent: message.context.parent(),
            content: &message.content,
            projection: (message.projection != message.content)
                .then_some(message.projection.as_str()),
            created_at: message.created_at,
            tools: &message.tools,
            attachments: &message.attachments,
            display_content: (self.display_content != message.content)
                .then_some(self.display_content.as_str()),
            display_projection: (self.display_projection != message.projection)
                .then_some(self.display_projection.as_str()),
            display_tools: &self.display_tools,
            display_attachments: &self.display_attachments,
            content_fingerprint: &self.content_fingerprint,
            analytical_nul: self.analytical_nul,
            origin: message.origin.as_str(),
            source: &message.source,
            dialogue_characters: self.dialogue_characters,
            has_dialogue: self.has_dialogue,
        }
    }
}

impl Row<'_> {
    /// BLAKE3 of the statement and every value it is given but the ordinal,
    /// so a change to either rewrites the row.
    pub(super) fn digest(&self) -> Result<String, AppError> {
        self.digest_and_size().map(|(digest, _)| digest)
    }

    pub(super) fn digest_and_size(&self) -> Result<(String, usize), AppError> {
        let values = serde_json::to_vec(self)
            .map_err(|_| AppError::internal("could not encode a message row"))?;
        let mut hasher = blake3::Hasher::new();
        hasher.update(INSERT.as_bytes());
        hasher.update(&values);
        Ok((hasher.finalize().to_hex().to_string(), values.len()))
    }

    pub(super) async fn insert(
        &self,
        connection: &mut PgConnection,
        identity: &Identity,
        digest: &str,
        input: &str,
    ) -> Result<(), AppError> {
        sqlx::query(INSERT)
            .bind(&identity.group_id)
            .bind(&identity.node_id)
            .bind(self.id)
            .bind(self.chat_id)
            .bind(self.message.ordinal)
            .bind(self.role)
            .bind(self.context_parent)
            .bind(self.content.as_bytes())
            .bind(self.projection.map(str::as_bytes))
            .bind(self.created_at)
            .bind(JsonText(self.tools))
            .bind(JsonText(self.attachments))
            .bind(self.display_content)
            .bind(self.display_projection)
            .bind(Json(self.display_tools))
            .bind(Json(self.display_attachments))
            .bind(self.content_fingerprint)
            .bind(self.analytical_nul)
            .bind(self.origin)
            .bind(digest)
            .bind(input)
            .bind(self.source.as_ref().map(JsonText))
            .bind(self.dialogue_characters)
            .bind(self.has_dialogue)
            .execute(connection)
            .await
            .map_err(database)?;
        Ok(())
    }
}

/// A digest of everything a row is computed from: the message as given, its
/// ordinal included, the chat's NUL flag, this statement and the code that
/// computes the row, and the masking rules. Equal digests mean equal rows,
/// so a stored row with this digest is kept without being computed again.
pub(super) fn input(nul: bool, message: &MessageRecord) -> Result<String, AppError> {
    static CODE: std::sync::OnceLock<blake3::Hash> = std::sync::OnceLock::new();
    let code = CODE.get_or_init(|| {
        let mut hasher = blake3::Hasher::new();
        for part in [
            include_str!("message.rs"),
            include_str!("../value.rs"),
            INSERT,
            crate::redaction::rules(),
        ] {
            hasher.update(&(part.len() as u64).to_le_bytes());
            hasher.update(part.as_bytes());
        }
        hasher.finalize()
    });
    let values = serde_json::to_vec(message)
        .map_err(|_| AppError::internal("could not encode a message"))?;
    let mut hasher = blake3::Hasher::new();
    hasher.update(code.as_bytes());
    hasher.update(&[u8::from(nul)]);
    hasher.update(&values);
    Ok(hasher.finalize().to_hex().to_string())
}
