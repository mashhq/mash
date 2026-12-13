//! Derived identifiers share the canonical writer's transaction and locks.
use super::{HistoryStore, database};
use crate::{AppError, shared::server::Identity};
use mash_model::{
    references::{self, Filter, Kind, Reference},
    tools::Activity,
};
use sqlx::{FromRow, PgConnection, types::Json};
use std::collections::BTreeMap;

#[derive(FromRow)]
struct Chat {
    provider: String,
    #[sqlx(try_from = "super::value::OptionalUtf8")]
    repository: Option<String>,
    #[sqlx(try_from = "super::value::OptionalUtf8")]
    project: Option<String>,
    #[sqlx(try_from = "super::value::OptionalUtf8")]
    main_project: Option<String>,
}

/// Another chat's recorded place on the same machine.
#[derive(FromRow)]
struct Place {
    #[sqlx(try_from = "super::value::OptionalUtf8")]
    repository: Option<String>,
    #[sqlx(try_from = "super::value::OptionalUtf8")]
    project: Option<String>,
    #[sqlx(try_from = "super::value::OptionalUtf8")]
    main_project: Option<String>,
    latest: i64,
}

#[derive(FromRow)]
struct Message {
    id: String,
    #[sqlx(try_from = "super::value::Utf8")]
    content: String,
    #[sqlx(try_from = "super::value::Utf8")]
    projection: String,
    tools: Json<Activity>,
}

pub(super) async fn derive(
    connection: &mut PgConnection,
    identity: &Identity,
    chat: &str,
) -> Result<(), AppError> {
    let metadata = sqlx::query_as::<_, Chat>("SELECT provider,repository,project,main_project FROM mash.chats WHERE group_id=$1 AND node_id=$2 AND id=$3")
        .bind(&identity.group_id).bind(&identity.node_id).bind(chat).fetch_one(&mut *connection).await.map_err(database)?;
    // Checkouts the machine's other chats recorded place paths outside this
    // chat's own. One recorded later applies when this chat is next written.
    let places = sqlx::query_as::<_, Place>("SELECT repository,project,main_project,max(coalesce(updated_at,created_at,0))::bigint AS latest FROM mash.chats WHERE group_id=$1 AND node_id=$2 AND id<>$3 AND project IS NOT NULL GROUP BY 1,2,3")
        .bind(&identity.group_id).bind(&identity.node_id).bind(chat).fetch_all(&mut *connection).await.map_err(database)?;
    let messages = sqlx::query_as::<_, Message>("SELECT id,content,projection,tools FROM mash.message_details WHERE group_id=$1 AND node_id=$2 AND chat_id=$3 ORDER BY ordinal")
        .bind(&identity.group_id).bind(&identity.node_id).bind(chat).fetch_all(&mut *connection).await.map_err(database)?;
    let rows = crate::blocking(move || {
        let provider = metadata
            .provider
            .parse()
            .map_err(|_| AppError::database_data("invalid history provider"))?;
        let places: Vec<_> = places
            .iter()
            .map(|place| references::Place {
                folder: place.project.as_deref(),
                main_folder: place.main_project.as_deref(),
                repository: place.repository.as_deref(),
                latest: place.latest,
            })
            .collect();
        let chat = references::Chat {
            provider,
            repository: metadata.repository.as_deref(),
            folder: metadata.project.as_deref(),
            main_folder: metadata.main_project.as_deref(),
            places: &places,
        };
        let messages: Vec<_> = messages
            .iter()
            .map(|message| references::Message {
                id: &message.id,
                dialogue: &message.projection,
                content: &message.content,
                tools: &message.tools.0,
            })
            .collect();
        Ok(references::extract(&chat, &messages))
    })
    .await?;
    write(connection, identity, chat, &rows).await?;
    sqlx::query(
        "UPDATE mash.chats SET references_version=1 WHERE group_id=$1 AND node_id=$2 AND id=$3",
    )
    .bind(&identity.group_id)
    .bind(&identity.node_id)
    .bind(chat)
    .execute(connection)
    .await
    .map_err(database)?;
    Ok(())
}

/// Write the chat's references by difference against what is stored.
async fn write(
    connection: &mut PgConnection,
    identity: &Identity,
    chat: &str,
    rows: &[Reference],
) -> Result<(), AppError> {
    let rows = rows
        .iter()
        .map(|row| {
            let encoded = serde_json::to_vec(row)
                .map_err(|_| AppError::internal("encode reference identity"))?;
            Ok((row, blake3::hash(&encoded).to_hex().to_string()))
        })
        .collect::<Result<Vec<_>, AppError>>()?;
    // A row's identifier is a digest of all of it, so written by difference
    // an equal identifier is an equal row and stays.
    let ids: Vec<&str> = rows.iter().map(|(_, id)| id.as_str()).collect();
    sqlx::query("DELETE FROM mash.chat_references WHERE group_id=$1 AND node_id=$2 AND chat_id=$3 AND NOT id=ANY($4)")
        .bind(&identity.group_id)
        .bind(&identity.node_id)
        .bind(chat)
        .bind(&ids)
        .execute(&mut *connection)
        .await
        .map_err(database)?;
    let stored: std::collections::HashSet<String> = sqlx::query_scalar(
        "SELECT id FROM mash.chat_references WHERE group_id=$1 AND node_id=$2 AND chat_id=$3",
    )
    .bind(&identity.group_id)
    .bind(&identity.node_id)
    .bind(chat)
    .fetch_all(&mut *connection)
    .await
    .map_err(database)?
    .into_iter()
    .collect();
    let missing: Vec<_> = rows.iter().filter(|(_, id)| !stored.contains(id)).collect();
    for batch in missing.chunks(500) {
        let mut query = sqlx::QueryBuilder::new(
            "INSERT INTO mash.chat_references(group_id,node_id,chat_id,message_id,kind,repository,key,relation,id) ",
        );
        query.push_values(batch, |mut values, (row, id)| {
            values
                .push_bind(&identity.group_id)
                .push_bind(&identity.node_id)
                .push_bind(chat)
                .push_bind(&row.message_id)
                .push_bind(row.kind.as_str())
                .push_bind(&row.repository)
                .push_bind(&row.key)
                .push_bind(row.relation.as_str())
                .push_bind(id);
        });
        query
            .build()
            .execute(&mut *connection)
            .await
            .map_err(database)?;
    }
    Ok(())
}

/// Resumable, one chat per transaction; no native files, models or Qdrant.
/// The ordinary machine lock prevents a concurrent rewrite or forget from
/// racing the derivation. A second starting server rechecks after that lock.
pub(super) async fn backfill(store: &HistoryStore) -> Result<(), AppError> {
    loop {
        let pending: Option<(String, String, String)> = sqlx::query_as("SELECT group_id,node_id,id FROM mash.chats WHERE references_version=0 ORDER BY group_id,node_id,id LIMIT 1")
            .fetch_optional(&store.pool).await.map_err(database)?;
        let Some((group, node, chat)) = pending else {
            return Ok(());
        };
        let identity = super::node_identity(&group, &node);
        let mut transaction = store.pool.begin().await.map_err(database)?;
        sqlx::query(super::MACHINE_LOCK)
            .bind(&group)
            .bind(&node)
            .fetch_optional(&mut *transaction)
            .await
            .map_err(database)?;
        // Deriving reads the whole chat back.
        super::bulk_limits(&mut transaction).await?;
        let pending: bool = sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM mash.chats WHERE group_id=$1 AND node_id=$2 AND id=$3 AND references_version=0)")
            .bind(&group).bind(&node).bind(&chat).fetch_one(&mut *transaction).await.map_err(database)?;
        if pending {
            derive(&mut transaction, &identity, &chat).await?;
        }
        transaction.commit().await.map_err(database)?;
    }
}

impl HistoryStore {
    /// One chat's references in its messages' order, at most `limit`; `None`
    /// when the machine has no such chat.
    pub async fn chat_references(
        &self,
        identity: &Identity,
        chat: &str,
        limit: usize,
    ) -> Result<Option<Vec<Reference>>, AppError> {
        let exists: bool = sqlx::query_scalar(
            "SELECT EXISTS(SELECT 1 FROM mash.chats WHERE group_id=$1 AND node_id=$2 AND id=$3)",
        )
        .bind(&identity.group_id)
        .bind(&identity.node_id)
        .bind(chat)
        .fetch_one(&self.pool)
        .await
        .map_err(database)?;
        if !exists {
            return Ok(None);
        }
        let limit = i64::try_from(limit).unwrap_or(i64::MAX);
        let rows: Vec<Json<Reference>> = sqlx::query_scalar("SELECT jsonb_build_object('message_id',r.message_id,'kind',r.kind,'repository',r.repository,'key',r.key,'relation',r.relation) FROM mash.chat_references r JOIN mash.messages m ON m.group_id=r.group_id AND m.node_id=r.node_id AND m.id=r.message_id WHERE r.group_id=$1 AND r.node_id=$2 AND r.chat_id=$3 ORDER BY m.ordinal,r.kind,r.repository,r.key,r.relation LIMIT $4")
            .bind(&identity.group_id).bind(&identity.node_id).bind(chat).bind(limit)
            .fetch_all(&self.pool).await.map_err(database)?;
        Ok(Some(rows.into_iter().map(|Json(row)| row).collect()))
    }

    /// Indexed identifier lookup before catalogue sorting and pagination.
    pub async fn reference_matches(
        &self,
        identity: &Identity,
        filter: &Filter,
    ) -> Result<BTreeMap<String, Vec<Reference>>, AppError> {
        let pattern = match filter.kind {
            Kind::Commit => format!("{}%", filter.key),
            Kind::File => format!(
                "%/{}",
                filter
                    .key
                    .replace('\\', "\\\\")
                    .replace('%', "\\%")
                    .replace('_', "\\_")
            ),
            Kind::PullRequest | Kind::Issue => filter.key.clone(),
        };
        let rows: Vec<(String, Json<Reference>)> = sqlx::query_as("SELECT chat_id,jsonb_build_object('message_id',message_id,'kind',kind,'repository',repository,'key',key,'relation',relation) FROM mash.chat_references WHERE group_id=$1 AND node_id=$2 AND kind=$3 AND (key=$4 OR ($5 AND key LIKE $6)) ORDER BY chat_id,message_id,repository,key,relation")
            .bind(&identity.group_id).bind(&identity.node_id).bind(filter.kind.as_str()).bind(&filter.key)
            .bind(matches!(filter.kind, Kind::Commit | Kind::File)).bind(pattern)
            .fetch_all(&self.pool).await.map_err(database)?;
        let mut matches: BTreeMap<String, Vec<Reference>> = BTreeMap::new();
        for (chat, Json(reference)) in rows {
            matches.entry(chat).or_default().push(reference);
        }
        Ok(matches)
    }
}

#[cfg(test)]
mod tests;
