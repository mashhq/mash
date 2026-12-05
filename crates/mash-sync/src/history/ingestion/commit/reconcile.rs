use crate::{
    AppError,
    history::database,
    provider::Provider,
    shared::{
        protocol::{ChatRecord, MessageRecord},
        server::Identity,
    },
};
use mash_silver::{NormalizedMessage, ingestion::Chat};
use sqlx::{PgConnection, types::Json};

pub(super) async fn chat(
    connection: &mut PgConnection,
    identity: &Identity,
    id: &str,
) -> Result<(), AppError> {
    let sources: Vec<(String, String, Json<Chat>)> = sqlx::query_as("SELECT source_key,provider,metadata FROM mash.source_contributions WHERE group_id=$1 AND node_id=$2 AND chat_id=$3 ORDER BY modified_ns DESC,source_key")
        .bind(&identity.group_id).bind(&identity.node_id).bind(id).fetch_all(&mut *connection).await.map_err(database)?;
    let Some((selected, provider, metadata)) = sources.first() else {
        sqlx::query("DELETE FROM mash.chats WHERE group_id=$1 AND node_id=$2 AND id=$3")
            .bind(&identity.group_id)
            .bind(&identity.node_id)
            .bind(id)
            .execute(connection)
            .await
            .map_err(database)?;
        return Ok(());
    };
    let provider: Provider = provider
        .parse()
        .map_err(|_| AppError::database_data("invalid contribution provider"))?;
    if sources.iter().any(|(_, name, _)| name != provider.as_str()) {
        return Err(AppError::usage(
            "chat identity belongs to conflicting agents",
        ));
    }
    let messages = if provider == Provider::ClaudeCode {
        claude(connection, identity, &sources).await?
    } else {
        load(connection, identity, provider, selected).await?
    };
    let chat = ChatRecord {
        id: id.into(),
        provider,
        title: metadata.title.clone(),
        project: metadata.project.clone(),
        repository: metadata.repository.clone(),
        created_at: metadata.created_at,
        updated_at: metadata.updated_at,
        enrichment: Some(metadata.enrichment.clone()),
        subagent: metadata.subagent.clone(),
    };
    let messages = messages
        .into_iter()
        .map(|message| canonical(id, message))
        .collect::<Result<Vec<_>, _>>()?;
    validate_blobs(connection, identity, &messages).await?;
    crate::history::writing::replace_chat(connection, identity, &chat, &messages).await?;
    sqlx::query("UPDATE mash.chats SET ssh_copy=$4,source_session=$5 WHERE group_id=$1 AND node_id=$2 AND id=$3")
        .bind(&identity.group_id)
        .bind(&identity.node_id)
        .bind(id)
        .bind(metadata.ssh_copy)
        .bind(&metadata.source_session)
        .execute(connection)
        .await
        .map_err(database)?;
    Ok(())
}

async fn load(
    connection: &mut PgConnection,
    identity: &Identity,
    provider: Provider,
    source: &str,
) -> Result<Vec<NormalizedMessage>, AppError> {
    let rows: Vec<Json<NormalizedMessage>> = sqlx::query_scalar("SELECT message FROM mash.source_messages WHERE group_id=$1 AND node_id=$2 AND provider=$3 AND source_key=$4 ORDER BY ordinal")
        .bind(&identity.group_id).bind(&identity.node_id).bind(provider.as_str()).bind(source)
        .fetch_all(connection).await.map_err(database)?;
    Ok(rows.into_iter().map(|row| row.0).collect())
}

async fn claude(
    connection: &mut PgConnection,
    identity: &Identity,
    sources: &[(String, String, Json<Chat>)],
) -> Result<Vec<NormalizedMessage>, AppError> {
    let mut contributions = Vec::new();
    for (source, _, _) in sources {
        let rows: Vec<(String, Option<String>)> = sqlx::query_as("SELECT message_id,parent_id FROM mash.source_lineage WHERE group_id=$1 AND node_id=$2 AND provider='claude-code' AND source_key=$3")
            .bind(&identity.group_id).bind(&identity.node_id).bind(source).fetch_all(&mut *connection).await.map_err(database)?;
        let lineage: mash_silver::claude::Lineage = rows.into_iter().collect();
        for message in load(connection, identity, Provider::ClaudeCode, source).await? {
            let parent = lineage
                .get(&message.id)
                .ok_or_else(|| AppError::usage("Claude message has no lineage"))?
                .clone();
            contributions.push(Ok((message, parent)));
        }
    }
    // Reconciliation may spill large text payloads onto disk.
    tokio::task::spawn_blocking(move || {
        let (messages, _) = mash_silver::claude::reconcile(contributions)?;
        messages.into_rows()?.collect()
    })
    .await
    .map_err(|_| AppError::internal("Claude reconciliation task failed"))?
}

fn canonical(chat: &str, message: NormalizedMessage) -> Result<MessageRecord, AppError> {
    let mut message = std::borrow::Cow::Owned(message);
    NormalizedMessage::mask_private(&mut message);
    let message = message.into_owned();
    let attachments = message
        .attachments
        .into_iter()
        .map(|source| match source {
            crate::attachments::Source::Retained { metadata } => Ok(metadata),
            _ => Err(AppError::usage(
                "source attachment is not retained metadata",
            )),
        })
        .collect::<Result<_, _>>()?;
    let projection = message
        .dialogue_text
        .unwrap_or_else(|| message.content.clone());
    Ok(MessageRecord {
        id: message.id,
        chat_id: chat.into(),
        ordinal: message.ordinal,
        role: message.role,
        context: message.context,
        content: message.content,
        projection,
        created_at: message.created_at,
        tools: message.tools,
        attachments,
        generation: None,
        vector: None,
    })
}

async fn validate_blobs(
    connection: &mut PgConnection,
    identity: &Identity,
    messages: &[MessageRecord],
) -> Result<(), AppError> {
    for metadata in messages
        .iter()
        .flat_map(|message| &message.attachments)
        .filter(|metadata| metadata.availability == crate::attachments::Availability::Retained)
    {
        let exists: bool = sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM mash.attachments WHERE group_id=$1 AND node_id=$2 AND digest=$3 AND octet_length(content)=$4)")
            .bind(&identity.group_id).bind(&identity.node_id).bind(&metadata.digest)
            .bind(metadata.bytes.and_then(|bytes| i64::try_from(bytes).ok()))
            .fetch_one(&mut *connection).await.map_err(database)?;
        if !exists {
            return Err(AppError::usage(
                "source refers to an unavailable attachment",
            ));
        }
    }
    Ok(())
}
