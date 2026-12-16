use crate::shared::protocol::{ChatRecord, MessageRecord};
use crate::{AppError, attachments, message_context::MessageContext, role::Role, tools::Activity};
use mash_model::chat_start::{ChatStart, StartMode};
use mash_model::message_origin::MessageOrigin;
use sqlx::{FromRow, types::Json};

#[derive(FromRow)]
pub(super) struct ChatRow {
    pub delivery: Option<Json<mash_model::provenance::ChatOrigin>>,
    pub id: String,
    pub provider: String,
    #[sqlx(try_from = "super::value::OptionalUtf8")]
    pub title: Option<String>,
    #[sqlx(try_from = "super::value::OptionalUtf8")]
    pub project: Option<String>,
    #[sqlx(try_from = "super::value::OptionalUtf8")]
    pub repository: Option<String>,
    pub created_at: Option<i64>,
    pub updated_at: Option<i64>,
    pub enrichment: Option<Json<crate::silver::enrichment::Evidence>>,
    pub subagent: Option<Json<crate::silver::subagent::Subagent>>,
    pub started: String,
    pub started_via: Option<String>,
}

impl TryFrom<ChatRow> for ChatRecord {
    type Error = AppError;

    fn try_from(row: ChatRow) -> Result<Self, AppError> {
        Ok(Self {
            delivery: row.delivery.map(|value| value.0),
            id: row.id,
            provider: row
                .provider
                .parse()
                .map_err(|_| AppError::database_data("invalid history provider"))?,
            title: row.title,
            project: row.project,
            repository: row.repository,
            created_at: row.created_at,
            updated_at: row.updated_at,
            enrichment: row.enrichment.map(|value| value.0),
            subagent: row.subagent.map(|value| value.0),
            started: ChatStart {
                mode: StartMode::parse(&row.started)
                    .ok_or_else(|| AppError::database_data("invalid chat start"))?,
                via: row.started_via,
            },
        })
    }
}

#[derive(FromRow)]
pub(super) struct MessageRow {
    pub source: Option<Json<mash_model::provenance::MessageSource>>,
    pub id: String,
    pub chat_id: String,
    pub ordinal: i64,
    pub role: String,
    pub context_parent: Option<String>,
    #[sqlx(try_from = "super::value::Utf8")]
    pub content: String,
    #[sqlx(try_from = "super::value::Utf8")]
    pub projection: String,
    pub created_at: Option<i64>,
    pub tools: Json<Activity>,
    pub attachments: Json<Vec<attachments::Metadata>>,
    pub origin: Origin,
}

/// A stored origin. The column's check admits only the names this build writes.
pub(super) struct Origin(MessageOrigin);

impl sqlx::Type<sqlx::Postgres> for Origin {
    fn type_info() -> sqlx::postgres::PgTypeInfo {
        <String as sqlx::Type<sqlx::Postgres>>::type_info()
    }
}

impl<'r> sqlx::Decode<'r, sqlx::Postgres> for Origin {
    fn decode(value: sqlx::postgres::PgValueRef<'r>) -> Result<Self, sqlx::error::BoxDynError> {
        let name = <&str as sqlx::Decode<sqlx::Postgres>>::decode(value)?;
        MessageOrigin::parse(name)
            .map(Self)
            .ok_or_else(|| "invalid message origin".into())
    }
}

impl From<MessageRow> for MessageRecord {
    fn from(row: MessageRow) -> Self {
        Self {
            source: row.source.map(|value| value.0),
            id: row.id,
            chat_id: row.chat_id,
            ordinal: row.ordinal,
            role: Role::from(row.role),
            context: MessageContext::from_parent(row.context_parent),
            content: row.content,
            projection: row.projection,
            created_at: row.created_at,
            tools: row.tools.0,
            attachments: row.attachments.0,
            origin: row.origin.0,
            generation: None,
            vector: None,
        }
    }
}
