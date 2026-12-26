use super::{HistoryStore, database, rows::ChatRow};
use crate::shared::protocol::ChatRecord;
use crate::views::documents::SearchMessage;
use crate::{AppError, message_context::MessageContext, role::Role, shared::server::Identity};
use futures_util::TryStreamExt as _;
use sqlx::{AssertSqlSafe, PgConnection};
use std::collections::BTreeMap;

#[cfg(test)]
mod window_tests;

const SEARCH_WINDOW_BYTES: i64 = 16 * 1024 * 1024;

// Keep both lookups parameterized by their full keys. A flat join can scan
// every payload on the machine for each matching message.
// Only this SQL fragment is interpolated; all input values are bound.
const SEARCH_WINDOW_INPUTS: &str = "FROM unnest($3::text[]) requested(id)
    CROSS JOIN LATERAL (
        SELECT id,chat_id,ordinal,role,created_at,context_parent
        FROM mash.messages WHERE group_id=$1 AND node_id=$2 AND chat_id=requested.id OFFSET 0
    ) m
    LEFT JOIN LATERAL (
        SELECT projection FROM mash.message_payload_values
        WHERE group_id=$1 AND node_id=$2 AND id=m.id OFFSET 0
    ) p ON true";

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

impl From<SearchRow> for SearchMessage {
    fn from(row: SearchRow) -> Self {
        Self {
            id: row.id,
            chat_id: row.chat_id,
            ordinal: row.ordinal,
            role: Role::from(row.role),
            projection: row.projection,
            created_at: row.created_at,
            context: MessageContext::from_parent(row.context_parent),
            generation: None,
            vector: None,
        }
    }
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
        let rows = sqlx::query_as::<_, SearchRow>(search_rows_sql())
            .bind(&identity.group_id)
            .bind(&identity.node_id)
            .bind([chat].as_slice())
            .fetch_all(&mut *transaction)
            .await
            .map_err(database)?;
        transaction.commit().await.map_err(database)?;
        Ok(rows.into_iter().map(SearchMessage::from).collect())
    }

    /// Fetch a prefix of the requested chats. The caller advances by the
    /// returned count. A large chat still fits by itself, preserving ancestry.
    pub(crate) async fn search_chat_window(
        &self,
        identity: &Identity,
        chats: &[String],
    ) -> Result<Vec<(ChatRecord, Vec<SearchMessage>)>, AppError> {
        let mut transaction = self.pool.begin().await.map_err(database)?;
        super::bulk_limits(&mut transaction).await?;
        let chats = if chats.len() > 1 {
            search_window_prefix(&mut transaction, identity, chats).await?
        } else {
            chats
        };
        let rows = sqlx::query_as::<_, ChatRow>(
            "SELECT id,provider,title,project,repository,created_at,updated_at,enrichment,subagent,started,started_via,delivery
             FROM mash.chats WHERE group_id=$1 AND node_id=$2 AND id=ANY($3)",
        )
        .bind(&identity.group_id)
        .bind(&identity.node_id)
        .bind(chats)
        .fetch_all(&mut *transaction)
        .await
        .map_err(database)?;
        let mut records = BTreeMap::new();
        for row in rows {
            records.insert(row.id.clone(), (ChatRecord::try_from(row)?, Vec::new()));
        }
        {
            let mut rows = sqlx::query_as::<_, SearchRow>(search_rows_sql())
                .bind(&identity.group_id)
                .bind(&identity.node_id)
                .bind(chats)
                .fetch(&mut *transaction);
            while let Some(row) = rows.try_next().await.map_err(database)? {
                let (_, messages) = records
                    .get_mut(&row.chat_id)
                    .ok_or_else(|| AppError::internal("search message has no chat"))?;
                messages.push(SearchMessage::from(row));
            }
        }
        transaction.commit().await.map_err(database)?;
        chats
            .iter()
            .map(|id| {
                records
                    .remove(id)
                    .ok_or_else(|| AppError::internal("history chat disappeared"))
            })
            .collect()
    }
}

fn search_rows_sql() -> AssertSqlSafe<String> {
    AssertSqlSafe(format!(
        "SELECT m.id,m.chat_id,m.ordinal,m.role,p.projection,m.created_at,m.context_parent
         {SEARCH_WINDOW_INPUTS} ORDER BY m.chat_id,m.ordinal"
    ))
}

async fn search_window_prefix<'a>(
    connection: &mut PgConnection,
    identity: &Identity,
    chats: &'a [String],
) -> Result<&'a [String], AppError> {
    // Include the row and its identifiers in the budget even when its
    // projection is empty. octet_length reads the stored byte length.
    let query = format!(
        "SELECT m.chat_id, sum(128 + octet_length(m.id) + octet_length(m.chat_id)
             + coalesce(octet_length(m.context_parent),0) + coalesce(octet_length(p.projection),0))::bigint
         {SEARCH_WINDOW_INPUTS} GROUP BY m.chat_id"
    );
    let rows = sqlx::query_as::<_, (String, i64)>(AssertSqlSafe(query))
        .bind(&identity.group_id)
        .bind(&identity.node_id)
        .bind(chats)
        .fetch_all(connection)
        .await
        .map_err(database)?;
    let sizes: BTreeMap<_, _> = rows.into_iter().collect();
    let mut bytes = 0i64;
    for (index, id) in chats.iter().enumerate() {
        bytes = bytes.saturating_add(sizes.get(id).copied().unwrap_or_default());
        if bytes > SEARCH_WINDOW_BYTES {
            return Ok(&chats[..index.max(1)]);
        }
    }
    Ok(chats)
}
