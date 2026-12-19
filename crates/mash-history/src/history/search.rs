use super::{HistoryStore, database};
use crate::views::documents::SearchMessage;
use crate::{AppError, message_context::MessageContext, role::Role, shared::server::Identity};
use sqlx::PgConnection;

#[derive(sqlx::FromRow)]
struct SearchRow {
    id: String,
    chat_id: String,
    ordinal: i64,
    role: String,
    #[sqlx(try_from = "super::value::Utf8")]
    projection: String,
    created_at: Option<i64>,
    context_parent: Option<String>,
}

impl HistoryStore {
    /// A blob is readable only while a retained message in this machine cites it.
    pub async fn attachment(
        &self,
        identity: &Identity,
        message: &str,
        digest: &str,
    ) -> Result<Option<Vec<u8>>, AppError> {
        sqlx::query_scalar("SELECT a.content FROM mash.attachments a WHERE a.group_id=$1 AND a.node_id=$2 AND a.digest=$4 AND EXISTS(SELECT 1 FROM mash.message_details m CROSS JOIN LATERAL jsonb_array_elements(m.display_attachments) item WHERE m.group_id=a.group_id AND m.node_id=a.node_id AND m.id=$3 AND item->>'digest'=a.digest AND item->>'availability'='retained')")
            .bind(&identity.group_id).bind(&identity.node_id).bind(message).bind(digest)
            .fetch_optional(&self.pool).await.map_err(database)
    }

    /// Fetch only dialogue projection and ancestry, excluding tool payloads and canonical text.
    /// The whole chat is one statement, so it runs under the bulk limit.
    pub async fn search_messages(
        &self,
        identity: &Identity,
        chat: &str,
    ) -> Result<Vec<SearchMessage>, AppError> {
        let mut transaction = self.pool.begin().await.map_err(database)?;
        super::bulk_limits(&mut transaction).await?;
        let messages = search_messages(&mut transaction, identity, chat).await?;
        transaction.commit().await.map_err(database)?;
        Ok(messages)
    }
}

async fn search_messages(
    connection: &mut PgConnection,
    identity: &Identity,
    chat: &str,
) -> Result<Vec<SearchMessage>, AppError> {
    let rows = sqlx::query_as::<_, SearchRow>("SELECT id,chat_id,ordinal,role,projection,created_at,context_parent FROM mash.message_details WHERE group_id=$1 AND node_id=$2 AND chat_id=$3 ORDER BY ordinal")
        .bind(&identity.group_id).bind(&identity.node_id).bind(chat).fetch_all(connection).await.map_err(database)?;
    Ok(rows
        .into_iter()
        .map(|row| SearchMessage {
            id: row.id,
            chat_id: row.chat_id,
            ordinal: row.ordinal,
            role: Role::from(row.role),
            projection: row.projection,
            created_at: row.created_at,
            context: MessageContext::from_parent(row.context_parent),
            generation: None,
            vector: None,
        })
        .collect())
}

#[cfg(any(test, feature = "test-support"))]
mod snapshot;
