use super::{HistoryStore, database, rows::ChatRow};
use crate::{AppError, chat_catalog::Chat, shared::server::Identity};
use sqlx::FromRow;
use std::collections::BTreeMap;

#[derive(FromRow)]
struct CatalogRow {
    #[sqlx(flatten)]
    chat: ChatRow,
    first_message_id: Option<String>,
    subagents: i64,
    #[sqlx(try_from = "super::value::OptionalUtf8")]
    parent_title: Option<String>,
    ssh_copy: bool,
    #[sqlx(try_from = "super::value::OptionalUtf8")]
    main_project: Option<String>,
}

#[derive(FromRow)]
struct SearchRow {
    #[sqlx(flatten)]
    chat: CatalogRow,
    message_id: String,
    ordinal: i64,
    turn_id: Option<String>,
    fingerprint: String,
}

pub struct SearchFact {
    pub chat: Chat,
    /// The message's position in its chat.
    pub ordinal: i64,
    pub turn_id: Option<String>,
    pub fingerprint: String,
}

/// One machine's chat listing. Each per-chat lookup must stay index-driven: the
/// subagent count uses `chats_parent`, since a scan of all chats per listed chat
/// made this statement quadratic.
pub(super) const CATALOG: &str = "SELECT c.id,c.provider,c.title,c.project,c.repository,c.created_at,c.updated_at,c.enrichment,c.subagent,c.started,c.started_via,c.delivery,c.ssh_copy,c.main_project,(SELECT title FROM mash.chats p WHERE p.group_id=c.group_id AND p.node_id=c.node_id AND p.id=c.parent_chat_id) AS parent_title,(SELECT id FROM mash.messages m WHERE m.group_id=c.group_id AND m.node_id=c.node_id AND m.chat_id=c.id ORDER BY ordinal LIMIT 1) AS first_message_id,(SELECT count(*) FROM mash.chats child WHERE child.group_id=c.group_id AND child.node_id=c.node_id AND child.parent_chat_id=c.id) AS subagents FROM mash.chats c WHERE c.group_id=$1 AND c.node_id=$2 ORDER BY c.id";

impl HistoryStore {
    /// Fetch canonical metadata and freshness evidence for a candidate batch
    /// in one statement, so every field describes the same database snapshot.
    pub async fn search_facts(
        &self,
        identity: &Identity,
        messages: &[String],
    ) -> Result<BTreeMap<String, SearchFact>, AppError> {
        let rows = sqlx::query_as::<_, SearchRow>("SELECT c.id,c.provider,c.title,c.project,c.repository,c.created_at,c.updated_at,c.enrichment,c.subagent,c.started,c.started_via,c.delivery,c.ssh_copy,c.main_project,(SELECT title FROM mash.chats p WHERE p.group_id=c.group_id AND p.node_id=c.node_id AND p.id=c.parent_chat_id) AS parent_title,NULL::text AS first_message_id,0::bigint AS subagents,m.id AS message_id,m.ordinal,m.turn_id,c.fingerprint FROM mash.messages m JOIN mash.chats c ON c.group_id=m.group_id AND c.node_id=m.node_id AND c.id=m.chat_id WHERE m.group_id=$1 AND m.node_id=$2 AND m.id=ANY($3)")
            .bind(&identity.group_id).bind(&identity.node_id).bind(messages).fetch_all(&self.pool).await.map_err(database)?;
        rows.into_iter()
            .map(|row| {
                Ok((
                    row.message_id,
                    SearchFact {
                        chat: row.chat.into_chat(identity)?,
                        ordinal: row.ordinal,
                        turn_id: row.turn_id,
                        fingerprint: row.fingerprint,
                    },
                ))
            })
            .collect()
    }

    pub async fn catalog(&self, identity: &Identity) -> Result<Vec<Chat>, AppError> {
        let rows = sqlx::query_as::<_, CatalogRow>(CATALOG)
            .bind(&identity.group_id)
            .bind(&identity.node_id)
            .fetch_all(&self.pool)
            .await
            .map_err(database)?;
        rows.into_iter()
            .map(|row| row.into_chat(identity))
            .collect()
    }

    pub async fn chat_metadata(
        &self,
        identity: &Identity,
        id: &str,
    ) -> Result<Option<Chat>, AppError> {
        let row = sqlx::query_as::<_, CatalogRow>("SELECT c.id,c.provider,c.title,c.project,c.repository,c.created_at,c.updated_at,c.enrichment,c.subagent,c.started,c.started_via,c.delivery,c.ssh_copy,c.main_project,(SELECT title FROM mash.chats p WHERE p.group_id=c.group_id AND p.node_id=c.node_id AND p.id=c.parent_chat_id) AS parent_title,NULL::text AS first_message_id,0::bigint AS subagents FROM mash.chats c WHERE c.group_id=$1 AND c.node_id=$2 AND c.id=$3")
            .bind(&identity.group_id).bind(&identity.node_id).bind(id).fetch_optional(&self.pool).await.map_err(database)?;
        row.map(|row| row.into_chat(identity)).transpose()
    }

    pub async fn fingerprinted_chats(
        &self,
        identity: &Identity,
    ) -> Result<BTreeMap<String, (String, u64)>, AppError> {
        let rows: Vec<(String, String, i64)> = sqlx::query_as("SELECT c.id,c.fingerprint,count(m.id) FROM mash.chats c LEFT JOIN mash.messages m ON m.group_id=c.group_id AND m.node_id=c.node_id AND m.chat_id=c.id WHERE c.group_id=$1 AND c.node_id=$2 GROUP BY c.id,c.fingerprint ORDER BY c.id")
            .bind(&identity.group_id).bind(&identity.node_id).fetch_all(&self.pool).await.map_err(database)?;
        rows.into_iter()
            .map(|(id, fingerprint, count)| {
                Ok((
                    id,
                    (
                        fingerprint,
                        u64::try_from(count)
                            .map_err(|_| AppError::database_data("negative message count"))?,
                    ),
                ))
            })
            .collect()
    }
}

impl CatalogRow {
    fn into_chat(self, identity: &Identity) -> Result<Chat, AppError> {
        let row = self;
        let record: crate::shared::protocol::ChatRecord = row.chat.try_into()?;
        Ok(Chat {
            references: Vec::new(),
            chat_id: record.id,
            provider: record.provider,
            node_id: identity.node_id.clone(),
            first_message_id: row.first_message_id,
            subagents: u32::try_from(row.subagents)
                .map_err(|_| AppError::database_data("invalid subagent count"))?,
            metadata: crate::search_results::ChatMetadata {
                delivery: record.delivery,
                subagent: record
                    .subagent
                    .map(|subagent| mash_storage::subagents::Subagent {
                        parent_chat_id: subagent.parent_chat_id,
                        parent_title: row.parent_title,
                        label: subagent.label,
                        role: subagent.role,
                        depth: subagent.depth,
                        finished: subagent.finished,
                        spawn_call_id: subagent.spawn_call_id,
                    }),
                enrichment: record.enrichment,
                title: record.title,
                project: record.project,
                repository: record.repository,
                created_at: record.created_at,
                updated_at: record.updated_at,
                ssh_copy: row.ssh_copy,
                main_project: row.main_project,
                project_key: None,
                project_name: None,
            },
        })
    }
}
