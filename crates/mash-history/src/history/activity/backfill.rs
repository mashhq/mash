//! Derive again, in the background, the chats an older rule derived or none
//! did, without holding back ingestion.
//!
//! A chat of a hundred thousand messages takes minutes to read and derive,
//! and ingestion commits wait at most 30 seconds for their machine's lock.
//! So the lock is never held while a chat is read or derived: each chat is
//! read in a read-only snapshot and derived in memory, and its rows are then
//! written in bounded steps, each a short transaction under the machine lock
//! that first checks the chat still holds the messages it was derived from.
//! A write or forget in between makes the check fail and the chat is left to
//! that write, which derives it with the current rules, or to the next pass.
//! The chat is marked derived only in the last step, so a chat whose steps
//! were cut short still reads as missing. Smaller chats go first.
use super::super::{HistoryStore, MACHINE_LOCK, database, derivation, derived::Table};
use super::{PROGRAMS_VERSION, SESSIONS_VERSION, SPANS_VERSION};
use crate::{AppError, shared::server::Identity};
use sqlx::{PgConnection, Postgres, Transaction};
use std::collections::HashMap;

/// Tool rows written in one step under the machine lock.
const STEP_ROWS: usize = 2_000;

/// How long a backfill step waits for its machine's lock before giving way:
/// ingestion takes the lock for every commit, and should not queue behind it.
const STEP_LOCK_WAIT: &str = "5s";

const PENDING: &str = "SELECT c.group_id,c.node_id,c.id,c.provider FROM mash.chats c
    WHERE c.sessions_version<$1 OR c.spans_version<$2 OR c.programs_version<$3
    ORDER BY (SELECT count(*) FROM mash.messages m
              WHERE (m.group_id,m.node_id,m.chat_id)=(c.group_id,c.node_id,c.id)),
             c.group_id,c.node_id,c.id";

const STILL_PENDING: &str =
    "SELECT EXISTS(SELECT 1 FROM mash.chats WHERE group_id=$1 AND node_id=$2 AND id=$3
    AND (sessions_version<$4 OR spans_version<$5 OR programs_version<$6))";

/// What the chat's messages are: their identities, places and digests. Any
/// write that changes a message changes its digest or its place.
const MARKER: &str = "SELECT count(*)::bigint,coalesce(md5(string_agg(id||':'||ordinal::text||':'||coalesce(digest,''),',' ORDER BY id)),'')
    FROM mash.messages WHERE group_id=$1 AND node_id=$2 AND chat_id=$3";

type Marker = (i64, String);

/// One pending chat as read in a snapshot.
struct Read {
    identity: Identity,
    chat: String,
    marker: Marker,
    tools: Vec<serde_json::Value>,
    sessions: Vec<serde_json::Value>,
    spans: Vec<serde_json::Value>,
}

impl HistoryStore {
    /// Derive again every chat whose sessions, spans or program fields an
    /// older rule made or none did, yielding to ingestion throughout.
    /// Returns how many chats it derived.
    pub async fn backfill_activity(&self) -> Result<u64, AppError> {
        let mut derived = 0;
        loop {
            let pending: Vec<(String, String, String, String)> = sqlx::query_as(PENDING)
                .bind(SESSIONS_VERSION)
                .bind(SPANS_VERSION)
                .bind(PROGRAMS_VERSION)
                .fetch_all(&self.pool)
                .await
                .map_err(database)?;
            if pending.is_empty() {
                return Ok(derived);
            }
            let mut progressed = false;
            for (group, node, chat, provider) in pending {
                let identity = super::super::node_identity(&group, &node);
                let Some(read) = self.read_pending(identity, chat, &provider).await? else {
                    continue;
                };
                if self.apply(&read).await? {
                    derived += 1;
                    progressed = true;
                }
            }
            if !progressed {
                // Every chat left changed while it was derived, or is still
                // being written: try again after the writes settle.
                tokio::time::sleep(std::time::Duration::from_secs(5)).await;
            }
        }
    }

    /// Read and derive one chat in a read-only snapshot, holding no lock a
    /// write waits for. `None` when it no longer needs deriving.
    async fn read_pending(
        &self,
        identity: Identity,
        chat: String,
        provider: &str,
    ) -> Result<Option<Read>, AppError> {
        let mut transaction = self.pool.begin().await.map_err(database)?;
        sqlx::query("SET TRANSACTION ISOLATION LEVEL REPEATABLE READ, READ ONLY")
            .execute(&mut *transaction)
            .await
            .map_err(database)?;
        super::super::bulk_limits(&mut transaction).await?;
        if !pending(&mut transaction, &identity, &chat).await? {
            return Ok(None);
        }
        let marker = marker(&mut transaction, &identity, &chat).await?;
        let messages = derivation::read(&mut transaction, &identity, &chat).await?;
        let turns: HashMap<String, String> = sqlx::query_as::<_, (String, String)>(
            "SELECT id,turn_id FROM mash.messages WHERE group_id=$1 AND node_id=$2 AND chat_id=$3 AND turn_id IS NOT NULL",
        )
        .bind(&identity.group_id)
        .bind(&identity.node_id)
        .bind(&chat)
        .fetch_all(&mut *transaction)
        .await
        .map_err(database)?
        .into_iter()
        .collect();
        transaction.commit().await.map_err(database)?;
        let provider = provider
            .parse()
            .map_err(|_| AppError::database_data("invalid history provider"))?;
        let (tools, runs) =
            super::super::tool_activity::compute(&chat, provider, &messages, &turns).await?;
        let (sessions, spans) = super::compute(&chat, &messages, &turns, &runs)?;
        Ok(Some(Read {
            identity,
            chat,
            marker,
            tools,
            sessions,
            spans,
        }))
    }

    /// Write a derived chat in bounded steps; `false` when it changed or
    /// was forgotten meanwhile, or ingestion held its machine.
    async fn apply(&self, read: &Read) -> Result<bool, AppError> {
        let ids: Vec<String> = read.tools.iter().map(super::super::derived::id).collect();
        for part in read.tools.chunks(STEP_ROWS) {
            let Some(mut transaction) = self.step(read).await? else {
                return Ok(false);
            };
            super::super::derived::write_part(
                &mut transaction,
                &read.identity,
                Table::ToolActivity,
                &read.chat,
                part.to_vec(),
            )
            .await?;
            transaction.commit().await.map_err(database)?;
        }
        let Some(mut transaction) = self.step(read).await? else {
            return Ok(false);
        };
        super::super::derived::delete_absent(
            &mut transaction,
            &read.identity,
            Table::ToolActivity,
            &read.chat,
            &ids,
        )
        .await?;
        super::write(
            &mut transaction,
            &read.identity,
            &read.chat,
            read.sessions.clone(),
            read.spans.clone(),
        )
        .await?;
        transaction.commit().await.map_err(database)?;
        Ok(true)
    }

    /// A short transaction under the chat's machine lock, if the lock comes
    /// within [`STEP_LOCK_WAIT`] and the chat is still pending and holds the
    /// messages it was derived from.
    async fn step(&self, read: &Read) -> Result<Option<Transaction<'_, Postgres>>, AppError> {
        let mut transaction = self.pool.begin().await.map_err(database)?;
        super::super::bulk_limits(&mut transaction).await?;
        sqlx::query("SELECT set_config('lock_timeout',$1,true)")
            .bind(STEP_LOCK_WAIT)
            .execute(&mut *transaction)
            .await
            .map_err(database)?;
        let locked = sqlx::query(MACHINE_LOCK)
            .bind(&read.identity.group_id)
            .bind(&read.identity.node_id)
            .fetch_optional(&mut *transaction)
            .await;
        match locked {
            Ok(Some(_)) => {}
            Ok(None) => return Ok(None),
            // Lock not available (SQLSTATE 55P03): ingestion has the machine.
            Err(error)
                if error
                    .as_database_error()
                    .and_then(sqlx::error::DatabaseError::code)
                    .as_deref()
                    == Some("55P03") =>
            {
                return Ok(None);
            }
            Err(error) => return Err(database(error)),
        }
        if !pending(&mut transaction, &read.identity, &read.chat).await?
            || marker(&mut transaction, &read.identity, &read.chat).await? != read.marker
        {
            return Ok(None);
        }
        Ok(Some(transaction))
    }
}

async fn pending(
    connection: &mut PgConnection,
    identity: &Identity,
    chat: &str,
) -> Result<bool, AppError> {
    sqlx::query_scalar(STILL_PENDING)
        .bind(&identity.group_id)
        .bind(&identity.node_id)
        .bind(chat)
        .bind(SESSIONS_VERSION)
        .bind(SPANS_VERSION)
        .bind(PROGRAMS_VERSION)
        .fetch_one(connection)
        .await
        .map_err(database)
}

async fn marker(
    connection: &mut PgConnection,
    identity: &Identity,
    chat: &str,
) -> Result<Marker, AppError> {
    sqlx::query_as(MARKER)
        .bind(&identity.group_id)
        .bind(&identity.node_id)
        .bind(chat)
        .fetch_one(connection)
        .await
        .map_err(database)
}
