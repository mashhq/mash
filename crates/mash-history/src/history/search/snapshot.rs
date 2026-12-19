//! Read stable search inputs for the overlapping publication experiment.
use super::{AppError, HistoryStore, Identity, SearchMessage, database, search_messages};
use crate::views::documents::ChatRecord;
use sqlx::{Postgres, Transaction};
use std::collections::BTreeMap;

impl HistoryStore {
    pub(crate) async fn publication_snapshot(
        &self,
        identity: &Identity,
    ) -> Result<(BTreeMap<String, String>, i64), AppError> {
        let mut snapshot = self.search_snapshot().await?;
        let revision = sqlx::query_scalar(
            "SELECT revision FROM mash.machines WHERE group_id=$1 AND node_id=$2",
        )
        .bind(&identity.group_id)
        .bind(&identity.node_id)
        .fetch_one(&mut *snapshot)
        .await
        .map_err(database)?;
        let rows = sqlx::query_as(
            "SELECT id,fingerprint FROM mash.chats WHERE group_id=$1 AND node_id=$2 ORDER BY id",
        )
        .bind(&identity.group_id)
        .bind(&identity.node_id)
        .fetch_all(&mut *snapshot)
        .await
        .map_err(database)?;
        snapshot.commit().await.map_err(database)?;
        Ok((rows.into_iter().collect(), revision))
    }

    pub(crate) async fn publication_chat(
        &self,
        identity: &Identity,
        id: &str,
        expected: &str,
    ) -> Result<Option<(ChatRecord, Vec<SearchMessage>)>, AppError> {
        let mut snapshot = self.search_snapshot().await?;
        let observed: Option<String> = sqlx::query_scalar(
            "SELECT fingerprint FROM mash.chats WHERE group_id=$1 AND node_id=$2 AND id=$3",
        )
        .bind(&identity.group_id)
        .bind(&identity.node_id)
        .bind(id)
        .fetch_optional(&mut *snapshot)
        .await
        .map_err(database)?;
        let chat = if observed.as_deref() == Some(expected) {
            let chat = super::super::reading::chat(&mut snapshot, identity, id)
                .await?
                .ok_or_else(|| AppError::internal("snapshot chat disappeared"))?;
            let messages = search_messages(&mut snapshot, identity, id).await?;
            Some((chat, messages))
        } else {
            None
        };
        snapshot.commit().await.map_err(database)?;
        Ok(chat)
    }

    async fn search_snapshot(&self) -> Result<Transaction<'_, Postgres>, AppError> {
        let mut snapshot = self.pool.begin().await.map_err(database)?;
        sqlx::query("SET TRANSACTION ISOLATION LEVEL REPEATABLE READ READ ONLY")
            .execute(&mut *snapshot)
            .await
            .map_err(database)?;
        super::super::bulk_limits(&mut snapshot).await?;
        Ok(snapshot)
    }
}
