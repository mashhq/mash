use super::{HistoryStore, database, rows::MessageRow};
use crate::{
    AppError,
    message_context::MessageContext,
    shared::{protocol::MessageRecord, server::Identity},
    storage::Message,
};
use sqlx::PgConnection;

impl HistoryStore {
    pub async fn page(
        &self,
        identity: &Identity,
        chat: &str,
        offset: u32,
        limit: u32,
    ) -> Result<Vec<Message>, AppError> {
        if limit == 0 || limit > 1000 {
            return Err(AppError::usage("chat page limit must be 1..1000"));
        }
        let rows = sqlx::query_as::<_, MessageRow>(
            "SELECT id,chat_id,ordinal,role,context_parent,content,projection,created_at,tools,attachments FROM mash.messages WHERE group_id=$1 AND node_id=$2 AND chat_id=$3 AND ordinal >= $4 ORDER BY ordinal LIMIT $5"
        )
            .bind(&identity.group_id)
            .bind(&identity.node_id)
            .bind(chat)
            .bind(i64::from(offset))
            .bind(i64::from(limit))
            .fetch_all(&self.pool)
            .await
            .map_err(database)?;
        Ok(rows
            .into_iter()
            .map(|row| message(row.into(), false))
            .collect())
    }

    pub async fn view(
        &self,
        identity: &Identity,
        id: &str,
        context: u32,
        projection: bool,
    ) -> Result<Vec<Message>, AppError> {
        if context > 1000 {
            return Err(AppError::usage("message context exceeds 1000"));
        }
        let mut transaction = self.pool.begin().await.map_err(database)?;
        sqlx::query("SET TRANSACTION ISOLATION LEVEL REPEATABLE READ, READ ONLY")
            .execute(&mut *transaction)
            .await
            .map_err(database)?;
        let Some(anchor) = record(&mut transaction, identity, id).await? else {
            return Ok(Vec::new());
        };
        let mut rows = if anchor.context == MessageContext::Linear {
            sqlx::query_as::<_, MessageRow>(
                "SELECT id,chat_id,ordinal,role,context_parent,content,projection,created_at,tools,attachments FROM mash.messages WHERE group_id=$1 AND node_id=$2 AND chat_id=$3 AND ordinal BETWEEN $4 AND $5 ORDER BY ordinal"
            )
                .bind(&identity.group_id)
                .bind(&identity.node_id)
                .bind(&anchor.chat_id)
                .bind(anchor.ordinal.saturating_sub(i64::from(context)))
                .bind(anchor.ordinal.saturating_add(i64::from(context)))
                .fetch_all(&mut *transaction)
                .await
                .map_err(database)?
                .into_iter()
                .map(MessageRecord::from)
                .collect()
        } else {
            branch(&mut transaction, identity, anchor, context).await?
        };
        rows.sort_by_key(|row| row.ordinal);
        transaction.commit().await.map_err(database)?;
        Ok(rows
            .into_iter()
            .map(|row| message(row, projection))
            .collect())
    }
}

async fn record(
    connection: &mut PgConnection,
    identity: &Identity,
    id: &str,
) -> Result<Option<MessageRecord>, AppError> {
    sqlx::query_as::<_, MessageRow>("SELECT id,chat_id,ordinal,role,context_parent,content,projection,created_at,tools,attachments FROM mash.messages WHERE group_id=$1 AND node_id=$2 AND id=$3")
        .bind(&identity.group_id)
        .bind(&identity.node_id)
        .bind(id)
        .fetch_optional(connection)
        .await
        .map(|row| row.map(MessageRecord::from))
        .map_err(database)
}

async fn branch(
    connection: &mut PgConnection,
    identity: &Identity,
    anchor: MessageRecord,
    context: u32,
) -> Result<Vec<MessageRecord>, AppError> {
    let chat = anchor.chat_id.clone();
    let mut child_id = anchor.id.clone();
    let mut child_ordinal = anchor.ordinal;
    let mut parent_id = anchor
        .context
        .parent()
        .filter(|id| !id.is_empty())
        .map(str::to_owned);
    let mut parent_ordinal = anchor.ordinal;
    let mut rows = vec![anchor];
    for _ in 0..context {
        let Some(parent) = parent_id else {
            break;
        };
        let Some(row) = record(connection, identity, &parent).await? else {
            break;
        };
        if row.chat_id != chat || row.ordinal >= parent_ordinal {
            return Err(AppError::database_data("invalid history ancestry"));
        }
        parent_ordinal = row.ordinal;
        parent_id = row
            .context
            .parent()
            .filter(|id| !id.is_empty())
            .map(str::to_owned);
        rows.push(row);
    }
    for _ in 0..context {
        let Some(row) = sqlx::query_as::<_, MessageRow>(
            "SELECT id,chat_id,ordinal,role,context_parent,content,projection,created_at,tools,attachments FROM mash.messages WHERE group_id=$1 AND node_id=$2 AND chat_id=$3 AND context_parent=$4 ORDER BY ordinal LIMIT 1"
        )
            .bind(&identity.group_id)
            .bind(&identity.node_id)
            .bind(&chat)
            .bind(&child_id)
            .fetch_optional(&mut *connection)
            .await
            .map_err(database)?
            .map(MessageRecord::from)
        else {
            break;
        };
        if row.ordinal <= child_ordinal {
            return Err(AppError::database_data("invalid history ancestry"));
        }
        child_ordinal = row.ordinal;
        child_id.clone_from(&row.id);
        rows.push(row);
    }
    Ok(rows)
}

fn message(record: MessageRecord, projection: bool) -> Message {
    let (content, dialogue) = if projection {
        (record.projection, None)
    } else {
        let dialogue = Message::dialogue_of(&record.role, &record.content, &record.projection);
        (record.content, dialogue)
    };
    Message {
        attachments: record.attachments,
        id: record.id,
        ordinal: record.ordinal,
        role: record.role,
        content,
        dialogue,
        created_at: record.created_at,
        tools: record.tools,
    }
}
