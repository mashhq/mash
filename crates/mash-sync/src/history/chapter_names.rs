//! The summary and chapter names a model wrote for a chat when it was
//! annotated (or, from older dashboards, when Mashy summarized it): a derived cache, kept with the boundaries each was
//! written for and deleted with the chat when it is forgotten or loses its
//! last source.
use super::{HistoryStore, database};
use crate::{
    AppError,
    shared::protocol::{annotations::SummarySentence, chapters::ChapterName},
    shared::server::Identity,
};
use sqlx::PgConnection;
use std::collections::HashMap;

/// What is kept for one chat.
#[derive(Debug, Default)]
pub struct StoredNames {
    /// The summary, with the digest of the chapters it was written for.
    pub summary: Option<(String, String)>,
    /// The summary's sentences with the note items each rests on, when an
    /// annotator wrote it over chapter notes.
    pub sentences: Vec<SummarySentence>,
    pub names: Vec<ChapterName>,
}

/// What to keep for one chat, written against the revision it was read at.
pub struct KeptNames<'a> {
    /// The chat's fingerprint when its chapters were found.
    pub fingerprint: &'a str,
    pub outline: &'a str,
    pub summary: &'a str,
    /// Its sentences and their note items, when written over notes.
    pub sentences: &'a [SummarySentence],
    pub names: &'a [ChapterName],
}

#[derive(sqlx::FromRow)]
struct Row {
    message_id: String,
    last_ordinal: i64,
    messages: i64,
    title: String,
    description: String,
}

impl From<Row> for ChapterName {
    fn from(row: Row) -> Self {
        Self {
            message_id: row.message_id,
            last_ordinal: row.last_ordinal,
            messages: u64::try_from(row.messages).unwrap_or(0),
            title: row.title,
            description: row.description,
        }
    }
}

#[derive(sqlx::FromRow)]
struct ChatRow {
    chat_id: String,
    #[sqlx(flatten)]
    name: Row,
}

impl HistoryStore {
    /// The summary and names kept for one chat, whatever chapters it has now.
    pub async fn chapter_names(
        &self,
        identity: &Identity,
        chat: &str,
    ) -> Result<StoredNames, AppError> {
        let summary: Option<(String, String)> = sqlx::query_as(
            "SELECT outline,summary FROM mash.chapter_summaries WHERE group_id=$1 AND node_id=$2 AND chat_id=$3",
        )
        .bind(&identity.group_id)
        .bind(&identity.node_id)
        .bind(chat)
        .fetch_optional(&self.pool)
        .await
        .map_err(database)?;
        let rows: Vec<Row> = sqlx::query_as(
            "SELECT message_id,last_ordinal,messages,title,description FROM mash.chapter_names WHERE group_id=$1 AND node_id=$2 AND chat_id=$3",
        )
        .bind(&identity.group_id)
        .bind(&identity.node_id)
        .bind(chat)
        .fetch_all(&self.pool)
        .await
        .map_err(database)?;
        let names = rows.into_iter().map(ChapterName::from).collect();
        let sentences: Vec<(String, Vec<String>)> = sqlx::query_as(
            "SELECT statement,sources FROM mash.chapter_summary_sentences
             WHERE group_id=$1 AND node_id=$2 AND chat_id=$3 ORDER BY ordinal",
        )
        .bind(&identity.group_id)
        .bind(&identity.node_id)
        .bind(chat)
        .fetch_all(&self.pool)
        .await
        .map_err(database)?;
        let sentences = sentences
            .into_iter()
            .map(|(statement, sources)| SummarySentence { statement, sources })
            .collect();
        Ok(StoredNames {
            summary,
            sentences,
            names,
        })
    }

    /// The names kept for several chats of one machine, in one read, by chat.
    pub async fn chapter_names_of(
        &self,
        identity: &Identity,
        chats: &[String],
    ) -> Result<HashMap<String, Vec<ChapterName>>, AppError> {
        let rows: Vec<ChatRow> = sqlx::query_as(
            "SELECT chat_id,message_id,last_ordinal,messages,title,description FROM mash.chapter_names WHERE group_id=$1 AND node_id=$2 AND chat_id=ANY($3)",
        )
        .bind(&identity.group_id)
        .bind(&identity.node_id)
        .bind(chats)
        .fetch_all(&self.pool)
        .await
        .map_err(database)?;
        let mut names = HashMap::<_, Vec<_>>::new();
        for row in rows {
            names
                .entry(row.chat_id)
                .or_default()
                .push(ChapterName::from(row.name));
        }
        Ok(names)
    }

    /// Replace one chat's summary and names, unless the chat changed or went
    /// since its chapters were found: then nothing is kept and the answer is
    /// false. The chat's own lock orders this against a forget, as for
    /// annotations, so a run naming chapters is not held up by a large
    /// source committing elsewhere on the machine.
    pub async fn keep_chapter_names(
        &self,
        identity: &Identity,
        chat: &str,
        kept: KeptNames<'_>,
    ) -> Result<bool, AppError> {
        let mut transaction = self.pool.begin().await.map_err(database)?;
        let current = super::annotations::lock_chat(&mut transaction, identity, chat).await?;
        if current.as_deref() != Some(kept.fingerprint) {
            transaction.rollback().await.map_err(database)?;
            return Ok(false);
        }
        forget_chapter_names(&mut transaction, identity, chat).await?;
        sqlx::query(
            "INSERT INTO mash.chapter_summaries(group_id,node_id,chat_id,outline,summary) VALUES($1,$2,$3,$4,$5)",
        )
        .bind(&identity.group_id)
        .bind(&identity.node_id)
        .bind(chat)
        .bind(kept.outline)
        .bind(kept.summary)
        .execute(&mut *transaction)
        .await
        .map_err(database)?;
        for (ordinal, sentence) in kept.sentences.iter().enumerate() {
            sqlx::query(
                "INSERT INTO mash.chapter_summary_sentences(group_id,node_id,chat_id,ordinal,statement,sources) VALUES($1,$2,$3,$4,$5,$6)",
            )
            .bind(&identity.group_id)
            .bind(&identity.node_id)
            .bind(chat)
            .bind(i32::try_from(ordinal).unwrap_or(i32::MAX))
            .bind(&sentence.statement)
            .bind(&sentence.sources)
            .execute(&mut *transaction)
            .await
            .map_err(database)?;
        }
        for name in kept.names {
            sqlx::query(
                "INSERT INTO mash.chapter_names(group_id,node_id,chat_id,message_id,last_ordinal,messages,title,description) VALUES($1,$2,$3,$4,$5,$6,$7,$8)",
            )
            .bind(&identity.group_id)
            .bind(&identity.node_id)
            .bind(chat)
            .bind(&name.message_id)
            .bind(name.last_ordinal)
            .bind(i64::try_from(name.messages).unwrap_or(i64::MAX))
            .bind(&name.title)
            .bind(&name.description)
            .execute(&mut *transaction)
            .await
            .map_err(database)?;
        }
        transaction.commit().await.map_err(database)?;
        Ok(true)
    }
}

/// Delete one chat's summary and names, as forgetting it does.
pub(super) async fn forget_chapter_names(
    connection: &mut PgConnection,
    identity: &Identity,
    chat: &str,
) -> Result<(), AppError> {
    for statement in [
        "DELETE FROM mash.chapter_summaries WHERE group_id=$1 AND node_id=$2 AND chat_id=$3",
        "DELETE FROM mash.chapter_names WHERE group_id=$1 AND node_id=$2 AND chat_id=$3",
    ] {
        sqlx::query(statement)
            .bind(&identity.group_id)
            .bind(&identity.node_id)
            .bind(chat)
            .execute(&mut *connection)
            .await
            .map_err(database)?;
    }
    Ok(())
}
