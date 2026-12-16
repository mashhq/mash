//! Annotations of chats: what the service's annotator wrote about a chat
//! and the facts it cited, kept by the chat's fingerprint when its dialogue
//! was read. A derived cache, written only when the person asked, never in a
//! chat's write; forgetting the chat or its losing its last source deletes
//! it, and a changed chat reads its annotation as stale.
use super::{HistoryStore, database};
use crate::AppError;
use crate::shared::protocol::annotations::{
    Annotation, Annotator, ChatRef, Claim, Fact, OTHER_LINE, PERSON_LINE, Source, State,
};
use crate::shared::server::Identity;
use sqlx::PgConnection;

mod background;
#[cfg(test)]
mod background_tests;
#[cfg(test)]
mod correction_tests;
mod corrections;
#[cfg(test)]
mod lock_tests;
mod notes;
mod runs;
#[cfg(test)]
mod summary_tests;
#[cfg(test)]
mod tests;
pub use background::{Decided, Wanted};
pub use notes::{Boundaries, KeptNote, StoredNote};
pub use runs::{RunRow, RunTotals};

/// One message of a chat's dialogue as stored, before masking.
#[derive(sqlx::FromRow)]
pub struct DialogueRow {
    pub id: String,
    pub ordinal: i64,
    pub role: String,
    pub origin: String,
    pub text: String,
}

/// What an annotation run needs to know of one selected chat.
#[derive(Debug, sqlx::FromRow)]
pub struct PlanRow {
    pub node_id: String,
    pub chat_id: String,
    pub fingerprint: String,
    pub subagent: bool,
    /// Dialogue messages the person wrote.
    pub person_messages: i64,
    /// Characters of dialogue the annotator would read, before its budget.
    pub characters: i64,
    pub lines: i64,
    /// Whether the person left the chat out of annotation, by itself, its
    /// agent or its project.
    pub excluded: bool,
    /// How this version's annotation for the chat's current content was
    /// written, if it was: ok, failed or excluded. The person's correction
    /// of that content stands for every version.
    pub status: Option<String>,
}

/// One annotation to keep, for the content it was read at.
pub struct Kept<'a> {
    pub chat: &'a str,
    pub annotator: Annotator,
    pub annotator_version: u32,
    pub model: &'a str,
    pub fingerprint: &'a str,
    pub prompt_digest: &'a str,
    pub run_id: Option<&'a str>,
    /// Ok with its facts, or failed or excluded with the reason.
    pub outcome: Result<&'a [Fact], (State, &'a str)>,
    pub input_tokens: Option<u64>,
    pub output_tokens: Option<u64>,
}

#[derive(sqlx::FromRow)]
struct LatestRow {
    annotator_version: i32,
    model: String,
    input_digest: String,
    source: String,
    prompt_digest: String,
    status: String,
    reason: Option<String>,
    written_at: i64,
    current: bool,
}

/// A chat's annotations, the latest first: the person's correction of its
/// current content, else the one most recently written.
const LATEST: &str =
    "SELECT a.annotator_version,a.model,a.input_digest,a.source,a.prompt_digest,a.status,
        a.reason,a.written_at,(a.input_digest=c.fingerprint) AS current
 FROM mash.chat_annotations a
 JOIN mash.chats c ON (c.group_id,c.node_id,c.id)=(a.group_id,a.node_id,a.chat_id)
 WHERE a.group_id=$1 AND a.node_id=$2 AND a.chat_id=$3 AND a.annotator=$4
 ORDER BY (a.source='person' AND a.input_digest=c.fingerprint) DESC,
          a.written_at DESC,a.annotator_version DESC,a.model,a.input_digest,a.source DESC LIMIT 1";

#[derive(sqlx::FromRow)]
struct FactRow {
    facet: String,
    value: Option<String>,
    subject: Option<String>,
    statement: String,
    message_id: String,
    quote: String,
    sources: Vec<String>,
}

fn count(value: Option<u64>) -> Option<i64> {
    value.map(|value| i64::try_from(value).unwrap_or(i64::MAX))
}

impl HistoryStore {
    /// What a run over `chats` would read, and how this version stands for
    /// each chat's current content. Chats not in history are left out.
    pub async fn annotation_plan(
        &self,
        group: &str,
        chats: &[ChatRef],
        annotator: Annotator,
        version: u32,
        model: &str,
    ) -> Result<Vec<PlanRow>, AppError> {
        let nodes: Vec<&str> = chats.iter().map(|chat| chat.node_id.as_str()).collect();
        let ids: Vec<&str> = chats.iter().map(|chat| chat.chat_id.as_str()).collect();
        sqlx::query_as::<_, PlanRow>(
            "SELECT c.node_id,c.id AS chat_id,c.fingerprint,(c.subagent IS NOT NULL) AS subagent,
                    coalesce(d.person,0) AS person_messages,coalesce(d.characters,0) AS characters,
                    coalesce(d.lines,0) AS lines,a.status,
                    mash.annotation_excluded(c.group_id,c.node_id,c.id,c.provider,c.repository,
                                             c.main_project,c.project) AS excluded
             FROM unnest($2::text[],$3::text[]) AS wanted(node_id,chat_id)
             JOIN mash.chats c ON (c.group_id,c.node_id,c.id)=($1,wanted.node_id,wanted.chat_id)
             LEFT JOIN LATERAL (
                 SELECT count(*) FILTER (WHERE m.role='user' AND m.origin='person') AS person,
                        count(*) AS lines,
                        sum(least(m.dialogue_characters,
                                  CASE WHEN m.role='user' AND m.origin='person' THEN $7 ELSE $8 END))::bigint
                            AS characters
                 FROM mash.message_details m
                 WHERE (m.group_id,m.node_id,m.chat_id)=(c.group_id,c.node_id,c.id)
                   AND m.has_dialogue AND m.role IN ('user','assistant')
             ) d ON true
             LEFT JOIN LATERAL (
                 SELECT a.status FROM mash.chat_annotations a
                 WHERE (a.group_id,a.node_id,a.chat_id,a.annotator,a.input_digest)
                     = (c.group_id,c.node_id,c.id,$4,c.fingerprint)
                   AND (a.source='person' OR (a.source='model' AND (a.annotator_version,a.model)=($5,$6)))
                 ORDER BY a.source='person' DESC LIMIT 1
             ) a ON true
             ORDER BY c.node_id,c.id",
        )
        .bind(group)
        .bind(&nodes)
        .bind(&ids)
        .bind(annotator.as_str())
        .bind(i32::try_from(version).unwrap_or(i32::MAX))
        .bind(model)
        .bind(i64::try_from(PERSON_LINE).unwrap_or(i64::MAX))
        .bind(i64::try_from(OTHER_LINE).unwrap_or(i64::MAX))
        .fetch_all(&self.pool)
        .await
        .map_err(database)
    }

    /// Keep one chat's annotation, replacing one of the same version written
    /// for the same content, unless the chat changed or went since its
    /// dialogue was read: then nothing is kept and the answer is false. The
    /// chat's own lock (`lock_chat`) orders this against a forget, a
    /// retirement and a change of the chat, and nothing else: a large source
    /// committing elsewhere on the machine does not hold it up.
    pub async fn keep_annotation(
        &self,
        identity: &Identity,
        kept: Kept<'_>,
    ) -> Result<bool, AppError> {
        let mut transaction = self.pool.begin().await.map_err(database)?;
        let current = lock_chat(&mut transaction, identity, kept.chat).await?;
        if current.as_deref() != Some(kept.fingerprint) {
            transaction.rollback().await.map_err(database)?;
            return Ok(false);
        }
        let version = i32::try_from(kept.annotator_version)
            .map_err(|_| AppError::usage("annotator version is out of range"))?;
        let key = (
            &identity.group_id,
            &identity.node_id,
            kept.chat,
            kept.annotator.as_str(),
            version,
            kept.model,
            kept.fingerprint,
        );
        sqlx::query(
            "DELETE FROM mash.chat_annotations WHERE group_id=$1 AND node_id=$2 AND chat_id=$3
               AND annotator=$4 AND annotator_version=$5 AND model=$6 AND input_digest=$7
               AND source='model'",
        )
        .bind(key.0)
        .bind(key.1)
        .bind(key.2)
        .bind(key.3)
        .bind(key.4)
        .bind(key.5)
        .bind(key.6)
        .execute(&mut *transaction)
        .await
        .map_err(database)?;
        let (status, reason, facts) = match kept.outcome {
            Ok(facts) => ("ok", None, facts),
            Err((State::Excluded, reason)) => ("excluded", Some(reason), &[][..]),
            Err((_, reason)) => ("failed", Some(reason), &[][..]),
        };
        sqlx::query(
            "INSERT INTO mash.chat_annotations(group_id,node_id,chat_id,annotator,annotator_version,
                 model,input_digest,prompt_digest,status,reason,run_id,input_tokens,output_tokens,written_at)
             VALUES($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11,$12,$13,$14)",
        )
        .bind(key.0)
        .bind(key.1)
        .bind(key.2)
        .bind(key.3)
        .bind(key.4)
        .bind(key.5)
        .bind(key.6)
        .bind(kept.prompt_digest)
        .bind(status)
        .bind(reason)
        .bind(kept.run_id)
        .bind(count(kept.input_tokens))
        .bind(count(kept.output_tokens))
        .bind(runs::now())
        .execute(&mut *transaction)
        .await
        .map_err(database)?;
        for (ordinal, fact) in facts.iter().enumerate() {
            sqlx::query(
                "INSERT INTO mash.chat_annotation_facts(group_id,node_id,chat_id,annotator,
                     annotator_version,model,input_digest,ordinal,facet,value,subject,statement,
                     message_id,quote,sources)
                 VALUES($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11,$12,$13,$14,$15)",
            )
            .bind(key.0)
            .bind(key.1)
            .bind(key.2)
            .bind(key.3)
            .bind(key.4)
            .bind(key.5)
            .bind(key.6)
            .bind(i32::try_from(ordinal).unwrap_or(i32::MAX))
            .bind(fact.claim.facet())
            .bind(fact.claim.value())
            .bind(fact.claim.subject())
            .bind(&fact.statement)
            .bind(&fact.message_id)
            .bind(&fact.quote)
            .bind(&fact.sources)
            .execute(&mut *transaction)
            .await
            .map_err(database)?;
        }
        transaction.commit().await.map_err(database)?;
        Ok(true)
    }

    /// A chat's latest annotation by `annotator`, with how it stands against
    /// the chat now: the person's correction of its current content, else
    /// the one most recently written. Its text is as stored: the caller
    /// masks it.
    pub async fn chat_annotation(
        &self,
        identity: &Identity,
        chat: &str,
        annotator: Annotator,
    ) -> Result<Option<Annotation>, AppError> {
        let mut connection = self.pool.acquire().await.map_err(database)?;
        Ok(latest(&mut connection, identity, chat, annotator)
            .await?
            .map(|(_, annotation)| annotation))
    }
}

/// A chat's latest annotation, with the row it was read from.
async fn latest(
    connection: &mut PgConnection,
    identity: &Identity,
    chat: &str,
    annotator: Annotator,
) -> Result<Option<(LatestRow, Annotation)>, AppError> {
    let latest: Option<LatestRow> = sqlx::query_as(LATEST)
        .bind(&identity.group_id)
        .bind(&identity.node_id)
        .bind(chat)
        .bind(annotator.as_str())
        .fetch_optional(&mut *connection)
        .await
        .map_err(database)?;
    let Some(latest) = latest else {
        return Ok(None);
    };
    let rows: Vec<FactRow> = sqlx::query_as(
        "SELECT facet,value,subject,statement,message_id,quote,sources FROM mash.chat_annotation_facts
         WHERE group_id=$1 AND node_id=$2 AND chat_id=$3 AND annotator=$4
           AND annotator_version=$5 AND model=$6 AND input_digest=$7 AND source=$8
         ORDER BY ordinal",
    )
    .bind(&identity.group_id)
    .bind(&identity.node_id)
    .bind(chat)
    .bind(annotator.as_str())
    .bind(latest.annotator_version)
    .bind(&latest.model)
    .bind(&latest.input_digest)
    .bind(&latest.source)
    .fetch_all(&mut *connection)
    .await
    .map_err(database)?;
    let facts = rows
        .into_iter()
        .filter_map(|row| {
            Some(Fact {
                claim: Claim::from_row(&row.facet, row.value.as_deref(), row.subject.as_deref())?,
                statement: row.statement,
                message_id: row.message_id,
                quote: row.quote,
                sources: row.sources,
            })
        })
        .collect();
    let state = match (latest.current, latest.status.as_str()) {
        (false, _) => State::Stale,
        (true, "ok") => State::Current,
        (true, "excluded") => State::Excluded,
        (true, _) => State::Failed,
    };
    let revision = crate::shared::protocol::annotations::revision(
        annotator.as_str(),
        i64::from(latest.annotator_version),
        &latest.model,
        &latest.input_digest,
        &latest.source,
        latest.written_at,
    );
    let annotation = Annotation {
        annotator,
        annotator_version: u32::try_from(latest.annotator_version).unwrap_or(0),
        model: latest.model.clone(),
        state,
        reason: latest.reason.clone(),
        written_at: latest.written_at,
        facts,
        source: Source::parse(&latest.source).unwrap_or_default(),
        revision,
    };
    Ok(Some((latest, annotation)))
}

/// Lock one chat's row against its change, its deletion (a forget, a lost
/// last source or the machine's retirement) and nothing else, for a writer
/// of what is derived from it: its annotations, chapter notes and the
/// person's corrections. The answer is its fingerprint once locked, or none
/// when it is gone or forgotten: a forget wins over any keep. Ingestion holds the row only while it writes that chat,
/// so a large source committing elsewhere on the machine does not hold a
/// keep up. Every deleter of these rows deletes the chat's row first (or
/// in the same transaction before them), so a keep that waited sees it gone.
pub(super) async fn lock_chat(
    connection: &mut PgConnection,
    identity: &Identity,
    chat: &str,
) -> Result<Option<String>, AppError> {
    sqlx::query("SELECT set_config('lock_timeout','10s',true)")
        .execute(&mut *connection)
        .await
        .map_err(database)?;
    sqlx::query_scalar(
        "SELECT c.fingerprint FROM mash.chats c WHERE c.group_id=$1 AND c.node_id=$2 AND c.id=$3
           AND NOT EXISTS (SELECT 1 FROM mash.tombstones t
                           WHERE (t.group_id,t.node_id,t.chat_id)=(c.group_id,c.node_id,c.id))
         FOR SHARE OF c",
    )
    .bind(&identity.group_id)
    .bind(&identity.node_id)
    .bind(chat)
    .fetch_optional(&mut *connection)
    .await
    .map_err(database)
}

/// Delete one chat's annotations, chapter notes, the person's corrections
/// and their receipts, its exclusion from annotation and its mark as being
/// sent in the background, as forgetting it does.
pub(super) async fn forget_annotations(
    connection: &mut PgConnection,
    identity: &Identity,
    chat: &str,
) -> Result<(), AppError> {
    for statement in [
        "DELETE FROM mash.chat_annotations WHERE group_id=$1 AND node_id=$2 AND chat_id=$3",
        "DELETE FROM mash.annotation_operations WHERE group_id=$1 AND node_id=$2 AND chat_id=$3",
        "DELETE FROM mash.chapter_notes WHERE group_id=$1 AND node_id=$2 AND chat_id=$3",
        "DELETE FROM mash.annotation_inflight WHERE group_id=$1 AND node_id=$2 AND chat_id=$3",
        "DELETE FROM mash.annotation_exclusions WHERE group_id=$1 AND kind='chat' AND node_id=$2 AND value=$3",
    ] {
        sqlx::query(statement)
            .bind(&identity.group_id)
            .bind(&identity.node_id)
            .bind(chat)
            .execute(&mut *connection)
            .await
            .map_err(database)?;
    }
    super::topics::forget_topics(connection, identity, chat).await
}
