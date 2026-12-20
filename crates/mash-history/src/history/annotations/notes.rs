//! Chapter notes in PostgreSQL: each kept by the chapter's first message
//! with the boundaries it was read for, by annotator version and model, so
//! a closed chapter keeps its note and only a chapter whose boundaries moved
//! (a growing chat's last) is written again. Kept under the chat's own lock
//! and only for the chat's fingerprint when its lines were read; a note that
//! failed is kept with why, so a run says so and a later run may try again.
use super::super::{HistoryStore, database};
use super::{DialogueRow, lock_chat, runs};
use crate::AppError;
use crate::shared::protocol::annotations::{ChapterNote, ItemKind, NoteItem, Speaker};
use crate::shared::server::Identity;

/// Characters of one stored dialogue text read before masking and cutting.
const LINE_TEXT: i32 = 4_000;
/// How long the read of one chapter's lines may take: a chapter of a very
/// large chat is read by its ordinals alone, but its texts may be long.
const READ_LIMIT: &str = "2min";

/// A chapter as its note was read: its first message, last ordinal and size.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Boundaries<'a> {
    pub message_id: &'a str,
    pub last_ordinal: i64,
    pub messages: i64,
}

/// One chapter's note to keep.
pub struct KeptNote<'a> {
    pub chat: &'a str,
    pub chapter: Boundaries<'a>,
    pub fingerprint: &'a str,
    pub annotator_version: u32,
    pub model: &'a str,
    pub prompt_digest: &'a str,
    pub run_id: Option<&'a str>,
    /// Its items, or why the note failed.
    pub outcome: Result<&'a [NoteItem], &'a str>,
    pub input_tokens: Option<u64>,
    pub output_tokens: Option<u64>,
}

/// A stored note, with whether it passed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StoredNote {
    pub note: ChapterNote,
    pub failed: Option<String>,
}

#[derive(sqlx::FromRow)]
struct NoteRow {
    message_id: String,
    last_ordinal: i64,
    messages: i64,
    status: String,
    reason: Option<String>,
}

#[derive(sqlx::FromRow)]
struct ItemRow {
    message_id: String,
    kind: String,
    value: Option<String>,
    subject: Option<String>,
    statement: String,
    cited: String,
    cited_by: String,
    quote: String,
}

fn signed(value: Option<u64>) -> Option<i64> {
    value.map(|value| i64::try_from(value).unwrap_or(i64::MAX))
}

impl HistoryStore {
    /// A chat's dialogue lines from `first` to `last` ordinal, with its
    /// fingerprint, or nothing when the chat is gone. Only those ordinals
    /// are read, under a longer statement limit than ordinary reads.
    pub async fn chapter_lines(
        &self,
        identity: &Identity,
        chat: &str,
        first: i64,
        last: i64,
    ) -> Result<Option<(String, Vec<DialogueRow>)>, AppError> {
        let mut transaction = self.pool.begin().await.map_err(database)?;
        sqlx::query("SET TRANSACTION ISOLATION LEVEL REPEATABLE READ, READ ONLY")
            .execute(&mut *transaction)
            .await
            .map_err(database)?;
        sqlx::query("SELECT set_config('statement_timeout',$1,true)")
            .bind(READ_LIMIT)
            .execute(&mut *transaction)
            .await
            .map_err(database)?;
        let fingerprint: Option<String> = sqlx::query_scalar(
            "SELECT fingerprint FROM mash.chats WHERE group_id=$1 AND node_id=$2 AND id=$3",
        )
        .bind(&identity.group_id)
        .bind(&identity.node_id)
        .bind(chat)
        .fetch_optional(&mut *transaction)
        .await
        .map_err(database)?;
        let Some(fingerprint) = fingerprint else {
            return Ok(None);
        };
        // The messages first, by the (group, node, chat, ordinal) index, and
        // then only their payloads: never the whole chat's.
        let rows = sqlx::query_as::<_, DialogueRow>(
            "SELECT m.id,m.ordinal,m.role,m.origin,left(p.display_projection,$6) AS text
             FROM mash.messages m
             JOIN mash.message_payload_values p USING (group_id,node_id,id)
             WHERE m.group_id=$1 AND m.node_id=$2 AND m.chat_id=$3
               AND m.ordinal BETWEEN $4 AND $5
               AND m.has_dialogue AND m.role IN ('user','assistant')
             ORDER BY m.ordinal",
        )
        .bind(&identity.group_id)
        .bind(&identity.node_id)
        .bind(chat)
        .bind(first)
        .bind(last)
        .bind(LINE_TEXT)
        .fetch_all(&mut *transaction)
        .await
        .map_err(database)?;
        transaction.rollback().await.map_err(database)?;
        Ok(Some((fingerprint, rows)))
    }

    /// A chat's first message, first and last ordinals and its number of
    /// messages: the whole chat read as one chapter, for a chat too short to
    /// have chapters. None when it has no messages.
    pub async fn chat_span(
        &self,
        identity: &Identity,
        chat: &str,
    ) -> Result<Option<(String, i64, i64, i64)>, AppError> {
        sqlx::query_as(
            "SELECT (array_agg(id ORDER BY ordinal))[1],min(ordinal),max(ordinal),count(*)
             FROM mash.messages WHERE group_id=$1 AND node_id=$2 AND chat_id=$3
             HAVING count(*) > 0",
        )
        .bind(&identity.group_id)
        .bind(&identity.node_id)
        .bind(chat)
        .fetch_optional(&self.pool)
        .await
        .map_err(database)
    }

    /// Every note kept for a chat by this version and model, whatever
    /// chapters the chat has now, in the order of their first messages.
    pub async fn chapter_notes(
        &self,
        identity: &Identity,
        chat: &str,
        version: u32,
        model: &str,
    ) -> Result<Vec<StoredNote>, AppError> {
        let version = i32::try_from(version).unwrap_or(i32::MAX);
        let notes: Vec<NoteRow> = sqlx::query_as(
            "SELECT message_id,last_ordinal,messages,status,reason FROM mash.chapter_notes
             WHERE group_id=$1 AND node_id=$2 AND chat_id=$3 AND annotator_version=$4 AND model=$5",
        )
        .bind(&identity.group_id)
        .bind(&identity.node_id)
        .bind(chat)
        .bind(version)
        .bind(model)
        .fetch_all(&self.pool)
        .await
        .map_err(database)?;
        let items: Vec<ItemRow> = sqlx::query_as(
            "SELECT message_id,kind,value,subject,statement,cited,cited_by,quote
             FROM mash.chapter_note_items
             WHERE group_id=$1 AND node_id=$2 AND chat_id=$3 AND annotator_version=$4 AND model=$5
             ORDER BY message_id,ordinal",
        )
        .bind(&identity.group_id)
        .bind(&identity.node_id)
        .bind(chat)
        .bind(version)
        .bind(model)
        .fetch_all(&self.pool)
        .await
        .map_err(database)?;
        Ok(notes
            .into_iter()
            .map(|row| {
                let items = items
                    .iter()
                    .filter(|item| item.message_id == row.message_id)
                    .filter_map(|item| {
                        Some(NoteItem {
                            kind: ItemKind::from_row(
                                &item.kind,
                                item.value.as_deref(),
                                item.subject.as_deref(),
                            )?,
                            statement: item.statement.clone(),
                            message_id: item.cited.clone(),
                            by: Speaker::parse(&item.cited_by)?,
                            quote: item.quote.clone(),
                        })
                    })
                    .collect();
                StoredNote {
                    failed: (row.status != "ok").then(|| row.reason.unwrap_or_default()),
                    note: ChapterNote {
                        message_id: row.message_id,
                        last_ordinal: row.last_ordinal,
                        messages: row.messages,
                        items,
                    },
                }
            })
            .collect())
    }

    /// Keep one chapter's note, replacing the one this version and model
    /// wrote for that chapter before, unless the chat changed or went since
    /// its lines were read: then nothing is kept and the answer is false.
    pub async fn keep_chapter_note(
        &self,
        identity: &Identity,
        kept: KeptNote<'_>,
    ) -> Result<bool, AppError> {
        let mut transaction = self.pool.begin().await.map_err(database)?;
        if lock_chat(&mut transaction, identity, kept.chat)
            .await?
            .as_deref()
            != Some(kept.fingerprint)
        {
            transaction.rollback().await.map_err(database)?;
            return Ok(false);
        }
        let version = i32::try_from(kept.annotator_version)
            .map_err(|_| AppError::usage("annotator version is out of range"))?;
        let chapter = &kept.chapter;
        sqlx::query(
            "DELETE FROM mash.chapter_notes WHERE group_id=$1 AND node_id=$2 AND chat_id=$3
               AND message_id=$4 AND annotator_version=$5 AND model=$6",
        )
        .bind(&identity.group_id)
        .bind(&identity.node_id)
        .bind(kept.chat)
        .bind(chapter.message_id)
        .bind(version)
        .bind(kept.model)
        .execute(&mut *transaction)
        .await
        .map_err(database)?;
        let (status, reason, items) = match kept.outcome {
            Ok(items) => ("ok", None, items),
            Err(reason) => ("failed", Some(reason), &[][..]),
        };
        sqlx::query(
            "INSERT INTO mash.chapter_notes(group_id,node_id,chat_id,message_id,last_ordinal,
                 messages,annotator_version,model,prompt_digest,status,reason,run_id,input_tokens,
                 output_tokens,written_at)
             VALUES($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11,$12,$13,$14,$15)",
        )
        .bind(&identity.group_id)
        .bind(&identity.node_id)
        .bind(kept.chat)
        .bind(chapter.message_id)
        .bind(chapter.last_ordinal)
        .bind(chapter.messages)
        .bind(version)
        .bind(kept.model)
        .bind(kept.prompt_digest)
        .bind(status)
        .bind(reason)
        .bind(kept.run_id)
        .bind(signed(kept.input_tokens))
        .bind(signed(kept.output_tokens))
        .bind(runs::now())
        .execute(&mut *transaction)
        .await
        .map_err(database)?;
        for (ordinal, item) in items.iter().enumerate() {
            let (value, subject) = match &item.kind {
                ItemKind::Choice { choice, subject } => (Some(choice.as_str()), Some(subject)),
                ItemKind::Sentence | ItemKind::Friction => (None, None),
            };
            sqlx::query(
                "INSERT INTO mash.chapter_note_items(group_id,node_id,chat_id,message_id,
                     annotator_version,model,ordinal,kind,value,subject,statement,cited,cited_by,
                     quote)
                 VALUES($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11,$12,$13,$14)",
            )
            .bind(&identity.group_id)
            .bind(&identity.node_id)
            .bind(kept.chat)
            .bind(chapter.message_id)
            .bind(version)
            .bind(kept.model)
            .bind(i32::try_from(ordinal).unwrap_or(i32::MAX))
            .bind(item.kind.as_str())
            .bind(value)
            .bind(subject)
            .bind(&item.statement)
            .bind(&item.message_id)
            .bind(item.by.as_str())
            .bind(&item.quote)
            .execute(&mut *transaction)
            .await
            .map_err(database)?;
        }
        transaction.commit().await.map_err(database)?;
        Ok(true)
    }
}
