use super::value::{JsonText, analytical, analytical_json, contains_nul};
use super::{Head, HistoryStore, database, token};
use crate::shared::protocol::{ChatRecord, MessageRecord};
use crate::{AppError, shared::server::Identity};
use sqlx::{PgConnection, types::Json};

impl HistoryStore {
    pub async fn admit(&self, identity: &Identity) -> Result<(), AppError> {
        crate::shared::validation::valid_id(&identity.group_id)?;
        crate::shared::validation::valid_id(&identity.node_id)?;
        sqlx::query("INSERT INTO mash.machines(group_id,node_id,instance,record_owner) VALUES ($1,$2,$3,$4) ON CONFLICT(group_id,node_id) DO NOTHING")
            .bind(&identity.group_id).bind(&identity.node_id).bind(token()?).bind(token()?)
            .execute(&self.pool).await.map_err(database)?;
        Ok(())
    }

    pub async fn retire(&self, identity: &Identity) -> Result<(), AppError> {
        // Deleting the machine cascades through all of its history.
        let mut transaction = self.write_bulk(identity).await?;
        super::projects::lookup::lock(&mut transaction, &identity.group_id).await?;
        sqlx::query("DELETE FROM mash.machines WHERE group_id=$1 AND node_id=$2")
            .bind(&identity.group_id)
            .bind(&identity.node_id)
            .execute(&mut *transaction)
            .await
            .map_err(database)?;
        sqlx::query(
            "INSERT INTO mash.machines(group_id,node_id,instance,record_owner) VALUES($1,$2,$3,$4)",
        )
        .bind(&identity.group_id)
        .bind(&identity.node_id)
        .bind(token()?)
        .bind(token()?)
        .execute(&mut *transaction)
        .await
        .map_err(database)?;
        super::projects::prune(&mut transaction, &identity.group_id).await?;
        transaction.commit().await.map_err(database)
    }

    pub async fn check_in(&self, identity: &Identity) -> Result<(), AppError> {
        let mut transaction = self.write(identity).await?;
        let head = sqlx::query_scalar::<_, Option<Json<Head>>>(
            "SELECT head FROM mash.machines WHERE group_id=$1 AND node_id=$2",
        )
        .bind(&identity.group_id)
        .bind(&identity.node_id)
        .fetch_one(&mut *transaction)
        .await
        .map_err(database)?;
        if let Some(Json(mut head)) = head {
            head.last_synced_at = Some(crate::history::now());
            put_head(&mut transaction, identity, &head).await?;
        }
        transaction.commit().await.map_err(database)
    }
}

pub(super) async fn put_head(
    connection: &mut PgConnection,
    identity: &Identity,
    head: &Head,
) -> Result<(), AppError> {
    sqlx::query("UPDATE mash.machines SET instance=$3,revision=$4,version=$5,head=$6 WHERE group_id=$1 AND node_id=$2")
        .bind(&identity.group_id).bind(&identity.node_id).bind(&head.instance)
        .bind(head.revision).bind(&head.version).bind(Json(head))
        .execute(connection).await.map_err(database)?;
    Ok(())
}

/// Replace one chat inside the caller's machine-locked history transaction.
/// The caller commits its operation receipt in that same transaction.
pub async fn replace_chat(
    connection: &mut PgConnection,
    identity: &Identity,
    chat: &ChatRecord,
    messages: &[MessageRecord],
) -> Result<(), AppError> {
    let Some(mut fingerprint) = begin_chat(connection, identity, chat).await? else {
        return Ok(());
    };
    for message in messages {
        write_message(connection, identity, chat, message).await?;
        fingerprint.push(message)?;
    }
    finish_chat(connection, identity, chat, &fingerprint.finish()).await
}

pub(super) async fn begin_chat(
    connection: &mut PgConnection,
    identity: &Identity,
    chat: &ChatRecord,
) -> Result<Option<crate::shared::reuse::Fingerprint>, AppError> {
    chat.validate_enrichment()?;
    chat.validate_subagent()?;
    if !chat.started.is_valid() {
        return Err(AppError::usage("invalid chat start"));
    }
    crate::shared::validation::valid_id(&chat.id)?;
    let forgotten: bool = sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM mash.tombstones WHERE group_id=$1 AND node_id=$2 AND provider=$3 AND chat_id=$4)")
        .bind(&identity.group_id).bind(&identity.node_id).bind(chat.provider.as_str()).bind(&chat.id)
        .fetch_one(&mut *connection).await.map_err(database)?;
    if forgotten {
        return Ok(None);
    }
    sqlx::query("DELETE FROM mash.chats WHERE group_id=$1 AND node_id=$2 AND id=$3")
        .bind(&identity.group_id)
        .bind(&identity.node_id)
        .bind(&chat.id)
        .execute(&mut *connection)
        .await
        .map_err(database)?;
    let policy = crate::redaction::Policy::ON;
    sqlx::query("INSERT INTO mash.chats(group_id,node_id,id,provider,title,project,repository,created_at,updated_at,enrichment,subagent,display_title,display_project,display_repository,analytical_nul,parent_chat_id,started,started_via) VALUES($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11,$12,$13,$14,$15,$16,$17,$18)")
        .bind(&identity.group_id).bind(&identity.node_id).bind(&chat.id).bind(chat.provider.as_str())
        .bind(chat.title.as_deref().map(str::as_bytes)).bind(chat.project.as_deref().map(str::as_bytes)).bind(chat.repository.as_deref().map(str::as_bytes)).bind(chat.created_at).bind(chat.updated_at)
        .bind(chat.enrichment.as_ref().map(JsonText)).bind(chat.subagent.as_ref().map(JsonText))
        .bind(chat.title.as_deref().map(|text| analytical(&policy.text(text))))
        .bind(chat.project.as_deref().map(|text| analytical(&policy.text(text))))
        .bind(chat.repository.as_deref().map(|text| analytical(&policy.text(text))))
        .bind(contains_nul(chat)?)
        .bind(chat.subagent.as_ref().and_then(|subagent| subagent.parent_chat_id.as_deref()))
        .bind(chat.started.mode.as_str()).bind(chat.started.via.as_deref())
        .execute(&mut *connection).await.map_err(database)?;
    let mut search_chat = chat.clone();
    search_chat.subagent = None;
    search_chat.started = mash_model::chat_start::ChatStart::default();
    Ok(Some(crate::shared::reuse::Fingerprint::new(&search_chat)?))
}

pub(super) async fn write_message(
    connection: &mut PgConnection,
    identity: &Identity,
    chat: &ChatRecord,
    message: &MessageRecord,
) -> Result<(), AppError> {
    let policy = crate::redaction::Policy::ON;
    if message.chat_id != chat.id {
        return Err(AppError::usage("message belongs to a different chat"));
    }
    crate::shared::validation::valid_id(&message.id)?;
    crate::attachments::validate_metadata(&message.attachments)?;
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
    sqlx::query(include_str!("writing_message.sql"))
        .bind(&identity.group_id)
        .bind(&identity.node_id)
        .bind(&message.id)
        .bind(&chat.id)
        .bind(message.ordinal)
        .bind(message.role.as_str())
        .bind(message.context.parent())
        .bind(message.content.as_bytes())
        .bind(message.projection.as_bytes())
        .bind(message.created_at)
        .bind(JsonText(&message.tools))
        .bind(JsonText(&message.attachments))
        .bind(analytical(&policy.text(&message.content)))
        .bind(analytical(&policy.projection(&message.projection)))
        .bind(Json(analytical_json(&display_tools)?))
        .bind(Json(analytical_json(&display_attachments)?))
        .bind(
            blake3::hash(message.content.as_bytes())
                .to_hex()
                .to_string(),
        )
        .bind(
            contains_nul(chat)?
                || message.content.contains('\0')
                || message.projection.contains('\0')
                || contains_nul(&message.tools)?
                || contains_nul(&message.attachments)?,
        )
        .bind(message.origin.as_str())
        .execute(&mut *connection)
        .await
        .map_err(database)?;
    Ok(())
}

pub(super) async fn finish_chat(
    connection: &mut PgConnection,
    identity: &Identity,
    chat: &ChatRecord,
    fingerprint: &str,
) -> Result<(), AppError> {
    super::turns::derive(connection, identity, &chat.id).await?;
    super::references::derive(connection, identity, &chat.id).await?;
    // Boxed to keep the tool derivation's state out of every writer's future.
    Box::pin(super::tool_activity::derive(
        connection,
        identity,
        &chat.id,
        chat.provider,
    ))
    .await?;
    sqlx::query(include_str!("writing_analytics.sql"))
        .bind(&identity.group_id)
        .bind(&identity.node_id)
        .bind(&chat.id)
        .execute(&mut *connection)
        .await
        .map_err(database)?;
    sqlx::query("UPDATE mash.chats SET fingerprint=$4 WHERE group_id=$1 AND node_id=$2 AND id=$3")
        .bind(&identity.group_id)
        .bind(&identity.node_id)
        .bind(&chat.id)
        .bind(fingerprint)
        .execute(&mut *connection)
        .await
        .map_err(database)?;
    // A folder seen under a new address may be a renamed repository.
    super::projects::chat(connection, identity, &chat.id).await
}
