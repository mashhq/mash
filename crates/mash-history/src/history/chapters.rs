//! What chapters read of one chat: its revision and its messages in order.
use super::{HistoryStore, database};
use crate::{AppError, chapters::Message, role::Role, shared::server::Identity};

#[derive(sqlx::FromRow)]
struct Row {
    id: String,
    ordinal: i64,
    role: String,
    person: bool,
    has_dialogue: bool,
    turn_id: Option<String>,
    context_parent: Option<String>,
    created_at: Option<i64>,
    #[sqlx(try_from = "super::value::OptionalUtf8")]
    request: Option<String>,
}

/// A chat as chapters read it, with the fingerprint that changes whenever
/// any of its messages does.
pub struct ChapterSource {
    pub fingerprint: String,
    pub messages: Vec<Message>,
}

impl HistoryStore {
    /// One chat's fingerprint and messages from one snapshot, or none when
    /// the chat is not stored. Only what a person typed carries its text.
    pub async fn chapter_source(
        &self,
        identity: &Identity,
        chat: &str,
    ) -> Result<Option<ChapterSource>, AppError> {
        let mut transaction = self.pool.begin().await.map_err(database)?;
        sqlx::query("SET TRANSACTION ISOLATION LEVEL REPEATABLE READ, READ ONLY")
            .execute(&mut *transaction)
            .await
            .map_err(database)?;
        let fingerprint: Option<String> = sqlx::query_scalar(
            "SELECT fingerprint FROM mash.chats WHERE group_id=$1 AND node_id=$2 AND id=$3",
        )
        .bind(&identity.group_id)
        .bind(&identity.node_id)
        .bind(chat)
        .fetch_optional(&mut *transaction)
        .await
        .map_err(database)?;
        let Some(fingerprint) = fingerprint else {
            transaction.rollback().await.map_err(database)?;
            return Ok(None);
        };
        let rows = sqlx::query_as::<_, Row>(
            "SELECT m.id,m.ordinal,m.role,m.origin='person' AS person,m.has_dialogue,m.turn_id,m.context_parent,m.created_at,CASE WHEN m.role='user' AND m.origin='person' AND m.has_dialogue THEN p.projection END AS request FROM mash.messages m LEFT JOIN mash.message_payload_values p USING (group_id,node_id,id) WHERE m.group_id=$1 AND m.node_id=$2 AND m.chat_id=$3 ORDER BY m.ordinal",
        )
        .bind(&identity.group_id)
        .bind(&identity.node_id)
        .bind(chat)
        .fetch_all(&mut *transaction)
        .await
        .map_err(database)?;
        transaction.rollback().await.map_err(database)?;
        let messages = rows
            .into_iter()
            .map(|row| Message {
                id: row.id,
                ordinal: row.ordinal,
                role: Role::from(row.role),
                person: row.person,
                dialogue: row.has_dialogue,
                text: row.request.unwrap_or_default(),
                created_at: row.created_at,
                turn: row.turn_id,
                parent: row.context_parent.filter(|parent| !parent.is_empty()),
                vector: None,
            })
            .collect();
        Ok(Some(ChapterSource {
            fingerprint,
            messages,
        }))
    }
}
