use crate::{
    AppError,
    history::database,
    provider::Provider,
    shared::{
        protocol::{ChatRecord, MessageRecord},
        server::Identity,
    },
};
use mash_ingest::{NormalizedMessage, ingestion::Chat};
use sqlx::{PgConnection, types::Json};

/// How much of a chat a commit can have changed, as proven by the
/// difference the commit itself applied (see `contribution::Diff`).
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Scope {
    /// Anything may have changed: read the source whole and re-derive.
    Full,
    /// The committing source was already the one this chat is derived from
    /// (or cannot become it: another source stays selected and this is not
    /// a Claude chat, whose derivation reads every contribution), and its
    /// messages (by chain), lineage and metadata are exactly what was
    /// stored, under the same interpretation. The stored chat already
    /// equals what a whole re-read and re-derivation would write, so both
    /// are skipped. Tombstoned chats never take this scope.
    Unchanged,
}

/// Commits that skipped the whole re-read and re-derivation, for tests.
#[cfg(test)]
pub(in crate::history) static SCOPED_SKIPS: std::sync::atomic::AtomicU64 =
    std::sync::atomic::AtomicU64::new(0);

#[tracing::instrument(name = "history_reconcile_chat", skip_all)]
pub(super) async fn chat(
    connection: &mut PgConnection,
    identity: &Identity,
    id: &str,
    scope: Scope,
) -> Result<(), AppError> {
    if scope == Scope::Unchanged {
        #[cfg(test)]
        SCOPED_SKIPS.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        return Ok(());
    }
    let sources: Vec<(String, String, Json<Chat>)> = sqlx::query_as("SELECT source_key,provider,metadata FROM mash.source_contributions WHERE group_id=$1 AND node_id=$2 AND chat_id=$3 ORDER BY modified_ns DESC,source_key")
        .bind(&identity.group_id).bind(&identity.node_id).bind(id).fetch_all(&mut *connection).await.map_err(database)?;
    let Some((selected, provider, metadata)) = sources.first() else {
        sqlx::query("DELETE FROM mash.chats WHERE group_id=$1 AND node_id=$2 AND id=$3")
            .bind(&identity.group_id)
            .bind(&identity.node_id)
            .bind(id)
            .execute(&mut *connection)
            .await
            .map_err(database)?;
        crate::history::chapter_names::forget_chapter_names(connection, identity, id).await?;
        crate::history::annotations::forget_annotations(connection, identity, id).await?;
        return crate::history::projects::prune(connection, &identity.group_id).await;
    };
    let provider: Provider = provider
        .parse()
        .map_err(|_| AppError::database_data("invalid contribution provider"))?;
    if sources.iter().any(|(_, name, _)| name != provider.as_str()) {
        return Err(AppError::usage(
            "chat identity belongs to conflicting agents",
        ));
    }
    let messages = super::stream::read(connection, identity, id, provider, selected).await?;
    let chat = ChatRecord {
        delivery: metadata.delivery.clone(),
        id: id.into(),
        provider,
        title: metadata.title.clone(),
        project: metadata.project.clone(),
        repository: metadata.repository.clone(),
        created_at: metadata.created_at,
        updated_at: metadata.updated_at,
        enrichment: Some(metadata.enrichment.clone()),
        subagent: metadata.subagent.clone(),
        started: metadata.started.clone(),
    };
    super::stream::write(connection, identity, &chat, messages).await?;
    // Like the copy marker, the main checkout is not part of the chat's
    // canonical record, so no search view or fingerprint depends on it.
    sqlx::query("UPDATE mash.chats SET ssh_copy=$4,source_session=$5,main_project=$6 WHERE group_id=$1 AND node_id=$2 AND id=$3")
        .bind(&identity.group_id)
        .bind(&identity.node_id)
        .bind(id)
        .bind(metadata.ssh_copy)
        .bind(&metadata.source_session)
        .bind(metadata.main_project.as_deref().map(str::as_bytes))
        .execute(&mut *connection)
        .await
        .map_err(database)?;
    crate::history::projects::lookup::chat(connection, identity, id).await
}

pub(super) fn canonical(chat: &str, message: NormalizedMessage) -> Result<MessageRecord, AppError> {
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
    let projection = if message.role == crate::role::Role::Tool {
        String::new()
    } else {
        message
            .dialogue_text
            .unwrap_or_else(|| message.content.clone())
    };
    Ok(MessageRecord {
        source: message.source,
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
        origin: message.origin,
    })
}

pub(super) async fn validate_blobs(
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
