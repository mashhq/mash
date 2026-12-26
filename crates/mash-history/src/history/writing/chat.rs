//! Write one chat by difference against what is stored.
//!
//! The result equals deleting the chat and writing it whole: the chat row is
//! rewritten with a fresh row's defaults, a message whose digest still
//! matches stays (its ordinal is corrected in place), a changed one is
//! replaced, a missing one is deleted with everything that cascades from it,
//! and every derived row is recomputed from the whole stored chat and written
//! by difference.
use super::super::database;
use super::super::value::{JsonText, analytical, contains_nul};
use super::message::{Batch, PreparedMessage};
use crate::shared::protocol::{ChatRecord, MessageRecord};
use crate::{AppError, shared::reuse::Fingerprint, shared::server::Identity};
use sqlx::PgConnection;
use std::collections::HashMap;

/// What one chat write did to its message rows.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Written {
    pub inserted: u64,
    pub replaced: u64,
    /// Unchanged but for their place in the chat.
    pub moved: u64,
    /// Unchanged rows that were written before what they were written from
    /// was recorded, or by other writer code: that is recorded now.
    pub noted: u64,
    pub kept: u64,
    pub removed: u64,
}

impl Written {
    /// Message rows written, deleted or moved.
    pub fn changed(&self) -> u64 {
        self.inserted + self.replaced + self.moved + self.noted + self.removed
    }
}

struct Stored {
    digest: Option<String>,
    input: Option<String>,
    ordinal: i64,
}

/// Where a stored row waits while the place it had is taken by another: past
/// any ordinal a chat can reach, and unique since ordinals are.
const PARKED: i64 = 1 << 40;

/// A chat being written: what was stored and what this write has seen.
pub(crate) struct ChatWrite {
    fingerprint: Fingerprint,
    /// Only chats that had no stored messages at the start can batch inserts.
    fresh: Option<Box<Batch>>,
    /// Stored rows this write has not reached yet.
    stored: HashMap<String, Stored>,
    /// Their places, which a chat's ordinals keep unique.
    places: HashMap<i64, String>,
    /// Whether the chat's own values hold a NUL, which every row records.
    nul: bool,
    /// What the derivations read of each message written.
    inputs: Vec<super::super::derivation::Input>,
    written: Written,
}

/// Pure row preparation can run while the transaction writes earlier rows.
#[derive(Clone, Copy)]
pub(in crate::history) struct RowPreparation {
    nul: bool,
    fresh: bool,
}

pub(in crate::history) struct PreparedInput {
    digest: String,
    fresh: Option<PreparedMessage>,
}

impl RowPreparation {
    pub(in crate::history) fn message(
        self,
        chat: &str,
        message: &MessageRecord,
    ) -> Result<PreparedInput, AppError> {
        let fresh = self
            .fresh
            .then(|| PreparedMessage::new(chat, self.nul, message))
            .transpose()?;
        let digest = super::message::input(self.nul, message)?;
        Ok(PreparedInput { digest, fresh })
    }
}

/// Start writing a chat inside the caller's machine-locked transaction, or
/// `None` when it is forgotten and must not be written.
pub(crate) async fn begin(
    connection: &mut PgConnection,
    identity: &Identity,
    chat: &ChatRecord,
) -> Result<Option<ChatWrite>, AppError> {
    chat.validate_enrichment()?;
    chat.validate_subagent()?;
    if let Some(delivery) = &chat.delivery {
        delivery.validate()?;
        if delivery.continued_from.as_deref() == Some(&chat.id) {
            return Err(AppError::usage("a chat cannot continue itself"));
        }
    }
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
    let policy = crate::redaction::Policy::ON;
    // Columns a fresh row would take from their defaults are reset too; the
    // callers set them again after the messages, as they did on a new row.
    sqlx::query("INSERT INTO mash.chats(group_id,node_id,id,provider,title,project,repository,created_at,updated_at,enrichment,subagent,display_title,display_project,display_repository,analytical_nul,parent_chat_id,started,started_via,delivery) VALUES($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11,$12,$13,$14,$15,$16,$17,$18,$19)
        ON CONFLICT(group_id,node_id,id) DO UPDATE SET provider=EXCLUDED.provider,title=EXCLUDED.title,project=EXCLUDED.project,repository=EXCLUDED.repository,created_at=EXCLUDED.created_at,updated_at=EXCLUDED.updated_at,enrichment=EXCLUDED.enrichment,subagent=EXCLUDED.subagent,display_title=EXCLUDED.display_title,display_project=EXCLUDED.display_project,display_repository=EXCLUDED.display_repository,analytical_nul=EXCLUDED.analytical_nul,parent_chat_id=EXCLUDED.parent_chat_id,started=EXCLUDED.started,started_via=EXCLUDED.started_via,
            ssh_copy=DEFAULT,fingerprint=DEFAULT,source_session=DEFAULT,main_project=DEFAULT,references_version=DEFAULT,delivery=EXCLUDED.delivery")
        .bind(&identity.group_id).bind(&identity.node_id).bind(&chat.id).bind(chat.provider.as_str())
        .bind(chat.title.as_deref().map(str::as_bytes)).bind(chat.project.as_deref().map(str::as_bytes)).bind(chat.repository.as_deref().map(str::as_bytes)).bind(chat.created_at).bind(chat.updated_at)
        .bind(chat.enrichment.as_ref().map(JsonText)).bind(chat.subagent.as_ref().map(JsonText))
        .bind(chat.title.as_deref().map(|text| analytical(&policy.text(text))))
        .bind(chat.project.as_deref().map(|text| analytical(&policy.text(text))))
        .bind(chat.repository.as_deref().map(|text| analytical(&policy.text(text))))
        .bind(contains_nul(chat)?)
        .bind(chat.subagent.as_ref().and_then(|subagent| subagent.parent_chat_id.as_deref()))
        .bind(chat.started.mode.as_str()).bind(chat.started.via.as_deref())
        .bind(chat.delivery.as_ref().map(JsonText))
        .execute(&mut *connection).await.map_err(database)?;
    let stored: Vec<(String, Option<String>, Option<String>, i64)> = sqlx::query_as(
        "SELECT id,digest,input,ordinal FROM mash.messages WHERE group_id=$1 AND node_id=$2 AND chat_id=$3",
    )
    .bind(&identity.group_id)
    .bind(&identity.node_id)
    .bind(&chat.id)
    .fetch_all(&mut *connection)
    .await
    .map_err(database)?;
    let mut search_chat = chat.clone();
    search_chat.subagent = None;
    search_chat.delivery = None;
    search_chat.started = mash_model::chat_start::ChatStart::default();
    Ok(Some(ChatWrite {
        fingerprint: Fingerprint::new(&search_chat)?,
        fresh: stored.is_empty().then(Box::default),
        places: stored
            .iter()
            .map(|(id, _, _, ordinal)| (*ordinal, id.clone()))
            .collect(),
        stored: stored
            .into_iter()
            .map(|(id, digest, input, ordinal)| {
                (
                    id,
                    Stored {
                        digest,
                        input,
                        ordinal,
                    },
                )
            })
            .collect(),
        nul: contains_nul(chat)?,
        inputs: Vec::new(),
        written: Written::default(),
    }))
}

impl ChatWrite {
    pub(in crate::history) fn row_preparation(&self) -> RowPreparation {
        RowPreparation {
            fresh: self.fresh.is_some(),
            nul: self.nul,
        }
    }

    /// Write one message of the chat being written, in the chat's order.
    pub(crate) async fn message(
        &mut self,
        connection: &mut PgConnection,
        identity: &Identity,
        chat: &ChatRecord,
        message: &MessageRecord,
    ) -> Result<(), AppError> {
        let prepared = self.row_preparation().message(&chat.id, message)?;
        self.write_prepared(connection, identity, chat, message, &prepared)
            .await
    }

    pub(in crate::history) async fn write_prepared(
        &mut self,
        connection: &mut PgConnection,
        identity: &Identity,
        chat: &ChatRecord,
        message: &MessageRecord,
        prepared: &PreparedInput,
    ) -> Result<(), AppError> {
        let input = prepared.digest.as_str();
        if let Some(batch) = &mut self.fresh {
            let row = prepared
                .fresh
                .as_ref()
                .ok_or_else(|| AppError::internal("fresh message requires a prepared row"))?;
            batch
                .insert(connection, identity, &row.row(message), input)
                .await?;
            self.written.inserted += 1;
            return self.remember(message);
        }
        let stored = self.stored.remove(&message.id);
        if let Some(stored) = &stored {
            self.places.remove(&stored.ordinal);
        }
        match stored {
            // Written from the same message by the same code: the same row,
            // which may only have waited elsewhere for its place.
            Some(stored) if stored.input.as_deref() == Some(input) => {
                self.keep(connection, identity, chat, message, &stored, None)
                    .await?;
            }
            Some(stored) => {
                let prepared = PreparedMessage::new(&chat.id, self.nul, message)?;
                let row = prepared.row(message);
                let digest = row.digest()?;
                if stored.digest.as_deref() == Some(digest.as_str()) {
                    self.keep(connection, identity, chat, message, &stored, Some(input))
                        .await?;
                } else {
                    // Its payload and references go with it, as on a new chat.
                    remove(
                        connection,
                        identity,
                        &chat.id,
                        std::slice::from_ref(&message.id),
                    )
                    .await?;
                    self.vacate(connection, identity, &chat.id, message.ordinal)
                        .await?;
                    row.insert(connection, identity, &digest, input).await?;
                    self.written.replaced += 1;
                }
            }
            None => {
                let prepared = PreparedMessage::new(&chat.id, self.nul, message)?;
                let row = prepared.row(message);
                let digest = row.digest()?;
                self.vacate(connection, identity, &chat.id, message.ordinal)
                    .await?;
                row.insert(connection, identity, &digest, input).await?;
                self.written.inserted += 1;
            }
        }
        self.remember(message)
    }

    fn remember(&mut self, message: &MessageRecord) -> Result<(), AppError> {
        self.inputs
            .push(super::super::derivation::Input::of(message));
        self.fingerprint.push(message)
    }

    /// Keep a stored row that equals the message's: put it in its place if
    /// it is elsewhere, and record `input` when it was not recorded.
    async fn keep(
        &mut self,
        connection: &mut PgConnection,
        identity: &Identity,
        chat: &ChatRecord,
        message: &MessageRecord,
        stored: &Stored,
        input: Option<&str>,
    ) -> Result<(), AppError> {
        if stored.ordinal != message.ordinal {
            self.vacate(connection, identity, &chat.id, message.ordinal)
                .await?;
            self.written.moved += 1;
        } else if input.is_some() {
            self.written.noted += 1;
        } else {
            self.written.kept += 1;
            return Ok(());
        }
        sqlx::query("UPDATE mash.messages SET ordinal=$5,input=coalesce($6,input) WHERE group_id=$1 AND node_id=$2 AND chat_id=$3 AND id=$4")
            .bind(&identity.group_id).bind(&identity.node_id).bind(&chat.id).bind(&message.id).bind(message.ordinal).bind(input)
            .execute(connection).await.map_err(database)?;
        Ok(())
    }

    /// Move a stored row this write has not reached out of `ordinal`, which
    /// the chat now gives another message. It is placed again when reached,
    /// or deleted with the rest the chat no longer has.
    async fn vacate(
        &mut self,
        connection: &mut PgConnection,
        identity: &Identity,
        chat: &str,
        ordinal: i64,
    ) -> Result<(), AppError> {
        let Some(id) = self.places.remove(&ordinal) else {
            return Ok(());
        };
        let parked = ordinal + PARKED;
        place(connection, identity, chat, &id, parked).await?;
        if let Some(stored) = self.stored.get_mut(&id) {
            stored.ordinal = parked;
        }
        self.places.insert(parked, id);
        self.written.moved += 1;
        Ok(())
    }

    /// Delete what the chat no longer has, then derive.
    pub(crate) async fn finish(
        mut self,
        connection: &mut PgConnection,
        identity: &Identity,
        chat: &ChatRecord,
    ) -> Result<Written, AppError> {
        let inputs = super::super::derivation::ordered(self.inputs);
        let mut assigned_turns = None;
        if let Some(batch) = &mut self.fresh {
            if batch.holds_whole_chat(inputs.len()) {
                // The turn foreign key is deferred until commit. Insert each
                // message with its membership so the database writes it once.
                let turns = super::super::turns::prepare(&chat.id, &inputs).await?;
                Box::pin(batch.flush_with_turns(connection, &turns.members)).await?;
                assigned_turns = Some(turns);
            } else {
                Box::pin(batch.flush(connection)).await?;
            }
        }
        let mut written = self.written;
        let absent: Vec<String> = self.stored.into_keys().collect();
        written.removed = absent.len() as u64;
        remove(connection, identity, &chat.id, &absent).await?;
        if written.inserted >= BULK {
            statistics(connection, written.inserted).await?;
        }
        super::derive(
            connection,
            identity,
            chat,
            &self.fingerprint.finish(),
            &inputs,
            assigned_turns,
        )
        .await?;
        Ok(written)
    }
}

/// Messages inserted at once beyond which the derivations' plans need the
/// tables' statistics to account for them.
const BULK: u64 = 2_000;

/// Statistics for tables this transaction just filled. A new service's
/// tables have none until autovacuum, which cannot see an uncommitted chat:
/// a first chat of thousands of messages was then joined row by row against
/// whole tables and took minutes. When the stored count is far below what
/// was just inserted, analyze the tables the derivations read inside this
/// transaction, which sees its own rows, as archive import does.
async fn statistics(connection: &mut PgConnection, inserted: u64) -> Result<(), AppError> {
    let estimated: f64 = sqlx::query_scalar(
        "SELECT greatest(reltuples,0)::float8 FROM pg_class WHERE oid='mash.messages'::regclass",
    )
    .fetch_one(&mut *connection)
    .await
    .map_err(database)?;
    #[expect(clippy::cast_precision_loss, reason = "a rough comparison of counts")]
    let inserted = inserted as f64;
    if estimated >= inserted * 4.0 {
        return Ok(());
    }
    sqlx::query("ANALYZE mash.messages,mash.message_payloads,mash.message_analytics,mash.turns,mash.tool_activity,mash.chat_references")
        .execute(connection)
        .await
        .map_err(database)?;
    Ok(())
}

async fn place(
    connection: &mut PgConnection,
    identity: &Identity,
    chat: &str,
    id: &str,
    ordinal: i64,
) -> Result<(), AppError> {
    sqlx::query("UPDATE mash.messages SET ordinal=$5 WHERE group_id=$1 AND node_id=$2 AND chat_id=$3 AND id=$4")
        .bind(&identity.group_id).bind(&identity.node_id).bind(chat).bind(id).bind(ordinal)
        .execute(connection).await.map_err(database)?;
    Ok(())
}

async fn remove(
    connection: &mut PgConnection,
    identity: &Identity,
    chat: &str,
    ids: &[String],
) -> Result<(), AppError> {
    if ids.is_empty() {
        return Ok(());
    }
    sqlx::query(
        "DELETE FROM mash.messages WHERE group_id=$1 AND node_id=$2 AND chat_id=$3 AND id=ANY($4)",
    )
    .bind(&identity.group_id)
    .bind(&identity.node_id)
    .bind(chat)
    .bind(ids)
    .execute(connection)
    .await
    .map_err(database)?;
    Ok(())
}
