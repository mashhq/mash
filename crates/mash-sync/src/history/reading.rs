use super::{
    Head, HistoryStore, database,
    rows::{ChatRow, MessageRow},
};
use crate::shared::{
    protocol::{ChatRecord, MessageRecord, Tombstone},
    server::Identity,
};
use crate::{AppError, storage::Counts};
use sqlx::{PgConnection, types::Json};
use std::collections::BTreeMap;

impl HistoryStore {
    /// Upload ownership is retained independently from the canonical machine ID.
    pub async fn publisher(&self, identity: &Identity) -> Result<Option<String>, AppError> {
        sqlx::query_scalar::<_, Option<String>>(
            "SELECT ingestion_instance FROM mash.machines WHERE group_id=$1 AND node_id=$2",
        )
        .bind(&identity.group_id)
        .bind(&identity.node_id)
        .fetch_optional(&self.pool)
        .await
        .map_err(database)
        .map(Option::flatten)
    }

    pub async fn head(&self, identity: &Identity) -> Result<Option<Head>, AppError> {
        sqlx::query_scalar::<_, Option<Json<Head>>>(
            "SELECT head FROM mash.machines WHERE group_id=$1 AND node_id=$2",
        )
        .bind(&identity.group_id)
        .bind(&identity.node_id)
        .fetch_optional(&self.pool)
        .await
        .map_err(database)
        .map(|value| value.flatten().map(|head| head.0))
    }

    pub async fn heads(&self, group: &str) -> Result<BTreeMap<String, Head>, AppError> {
        let rows = sqlx::query_as::<_, (String, Json<Head>)>("SELECT node_id,head FROM mash.machines WHERE group_id=$1 AND head IS NOT NULL ORDER BY node_id")
            .bind(group).fetch_all(&self.pool).await.map_err(database)?;
        Ok(rows
            .into_iter()
            .map(|(node, head)| (node, head.0))
            .collect())
    }

    pub async fn nodes(&self, group: &str) -> Result<Vec<String>, AppError> {
        sqlx::query_scalar("SELECT node_id FROM mash.machines WHERE group_id=$1 ORDER BY node_id")
            .bind(group)
            .fetch_all(&self.pool)
            .await
            .map_err(database)
    }

    /// The machine's sources an earlier release read, when there are any.
    pub async fn reread(
        &self,
        identity: &Identity,
    ) -> Result<Option<crate::shared::Reread>, AppError> {
        // Each source is held to its own agent's current version.
        let (agents, versions) = super::interpretation::current();
        let rows: Vec<(String, i64, i64)> = sqlx::query_as(
            "SELECT c.provider,count(*) FILTER(WHERE v.provider IS NULL),count(*)
             FROM mash.source_contributions c
             LEFT JOIN unnest($3::text[],$4::bigint[]) v(provider,version)
               ON v.provider=c.provider AND v.version=c.interpretation_version
             WHERE c.group_id=$1 AND c.node_id=$2 GROUP BY c.provider",
        )
        .bind(&identity.group_id)
        .bind(&identity.node_id)
        .bind(&agents)
        .bind(&versions)
        .fetch_all(&self.pool)
        .await
        .map_err(database)?;
        let count = |value| {
            u64::try_from(value).map_err(|_| AppError::database_data("invalid source count"))
        };
        let mut reread = crate::shared::Reread {
            sources: 0,
            total: 0,
            agents: BTreeMap::new(),
        };
        for (provider, outdated, sources) in rows {
            let outdated = count(outdated)?;
            reread.sources += outdated;
            reread.total += count(sources)?;
            if outdated > 0 {
                let provider = provider
                    .parse()
                    .map_err(|_| AppError::database_data("unknown source agent"))?;
                reread.agents.insert(provider, outdated);
            }
        }
        Ok((reread.sources > 0).then_some(reread))
    }

    pub async fn counts(&self, identity: &Identity) -> Result<Counts, AppError> {
        let (chats, messages, searchable, users): (i64, i64, i64, i64) = sqlx::query_as(
            "SELECT (SELECT count(*) FROM mash.chats WHERE group_id=$1 AND node_id=$2),
                count(*), count(*) FILTER(WHERE projection_present),
                count(*) FILTER(WHERE projection_present AND role='user')
             FROM mash.messages WHERE group_id=$1 AND node_id=$2",
        )
        .bind(&identity.group_id)
        .bind(&identity.node_id)
        .fetch_one(&self.pool)
        .await
        .map_err(database)?;
        let count = |value| {
            u64::try_from(value).map_err(|_| AppError::database_data("invalid history count"))
        };
        Ok(Counts {
            chats: count(chats)?,
            messages: count(messages)?,
            searchable_messages: count(searchable)?,
            searchable_user_messages: Some(count(users)?),
            embeddings: 0,
        })
    }

    pub async fn chat(
        &self,
        identity: &Identity,
        id: &str,
    ) -> Result<Option<ChatRecord>, AppError> {
        chat(
            &mut *self.pool.acquire().await.map_err(database)?,
            identity,
            id,
        )
        .await
    }

    pub async fn chats(&self, identity: &Identity) -> Result<Vec<ChatRecord>, AppError> {
        let rows = sqlx::query_as::<_, ChatRow>("SELECT id,provider,title,project,repository,created_at,updated_at,enrichment,subagent,started,started_via,delivery FROM mash.chats WHERE group_id=$1 AND node_id=$2 ORDER BY id")
            .bind(&identity.group_id).bind(&identity.node_id)
            .fetch_all(&self.pool).await.map_err(database)?;
        rows.into_iter().map(ChatRecord::try_from).collect()
    }

    pub async fn chat_messages(
        &self,
        identity: &Identity,
        id: &str,
    ) -> Result<Vec<MessageRecord>, AppError> {
        messages(
            &mut *self.pool.acquire().await.map_err(database)?,
            identity,
            id,
        )
        .await
    }

    pub async fn fingerprints(
        &self,
        identity: &Identity,
    ) -> Result<BTreeMap<String, String>, AppError> {
        let rows = sqlx::query_as(
            "SELECT id,fingerprint FROM mash.chats WHERE group_id=$1 AND node_id=$2 ORDER BY id",
        )
        .bind(&identity.group_id)
        .bind(&identity.node_id)
        .fetch_all(&self.pool)
        .await
        .map_err(database)?;
        Ok(rows.into_iter().collect())
    }

    pub async fn tombstones(&self, identity: &Identity) -> Result<Vec<Tombstone>, AppError> {
        let rows: Vec<(String, String)> = sqlx::query_as("SELECT provider,chat_id FROM mash.tombstones WHERE group_id=$1 AND node_id=$2 ORDER BY provider,chat_id")
            .bind(&identity.group_id).bind(&identity.node_id)
            .fetch_all(&self.pool).await.map_err(database)?;
        rows.into_iter()
            .map(|(provider, chat_id)| {
                Ok(Tombstone {
                    provider: provider
                        .parse()
                        .map_err(|_| AppError::database_data("invalid tombstone provider"))?,
                    chat_id,
                })
            })
            .collect()
    }
}

pub(super) async fn chat(
    connection: &mut PgConnection,
    identity: &Identity,
    id: &str,
) -> Result<Option<ChatRecord>, AppError> {
    sqlx::query_as::<_, ChatRow>("SELECT id,provider,title,project,repository,created_at,updated_at,enrichment,subagent,started,started_via,delivery FROM mash.chats WHERE group_id=$1 AND node_id=$2 AND id=$3")
        .bind(&identity.group_id).bind(&identity.node_id).bind(id)
        .fetch_optional(connection).await.map_err(database)?
        .map(ChatRecord::try_from).transpose()
}

pub(super) async fn messages(
    connection: &mut PgConnection,
    identity: &Identity,
    chat: &str,
) -> Result<Vec<MessageRecord>, AppError> {
    let rows = sqlx::query_as::<_, MessageRow>("SELECT id,chat_id,ordinal,role,context_parent,content,projection,created_at,tools,attachments,origin,source FROM mash.message_details WHERE group_id=$1 AND node_id=$2 AND chat_id=$3 ORDER BY ordinal")
        .bind(&identity.group_id).bind(&identity.node_id).bind(chat)
        .fetch_all(connection).await.map_err(database)?;
    Ok(rows.into_iter().map(MessageRecord::from).collect())
}
