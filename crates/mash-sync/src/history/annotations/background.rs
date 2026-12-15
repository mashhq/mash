//! Background annotation's service state: the person's approval and pause,
//! their exclusions, the chats a group's background work may send next and
//! the marks of chats being sent, so a chat the service stopped in the
//! middle of is recorded as failed instead of sent again by itself.
use super::super::{HistoryStore, database};
use super::runs::now;
use crate::AppError;
use crate::shared::protocol::annotations::ChatRef;
use crate::shared::protocol::annotations::background::{
    Approval, Exclusion, ExclusionKind, Pause, PausedBy, Sending,
};

/// What the person decided for a group.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Decided {
    pub paused: Option<Pause>,
    pub approved: Option<Approval>,
}

/// The version background work sends with, and how long a chat must be
/// quiet first.
pub struct Wanted<'a> {
    pub group: &'a str,
    pub nodes: &'a [String],
    pub version: u32,
    pub model: &'a str,
    pub idle_ms: i64,
}

#[derive(sqlx::FromRow)]
struct DecidedRow {
    paused: bool,
    paused_by: Option<String>,
    paused_reason: Option<String>,
    paused_at: Option<i64>,
    approved_version: Option<i32>,
    approved_model: Option<String>,
    approved_prompt: Option<String>,
    approved_at: Option<i64>,
}

/// The chats of `$1` on machines `$2` without an annotation of version
/// `$3` and model `$4` (or the person's) for their current content, not
/// left out by the person, not a subagent's, not being sent, and not
/// annotated since `$5` (at most once in a quiet period); `last` is when
/// each was last active.
macro_rules! backlog {
    () => {
        "
    SELECT c.node_id,c.id AS chat_id,
           greatest(coalesce((SELECT max(s.ended_at) FROM mash.chat_sessions s
                              WHERE (s.group_id,s.node_id,s.chat_id)=(c.group_id,c.node_id,c.id)),0),
                    coalesce(c.updated_at,0),coalesce(c.created_at,0)) AS last
    FROM mash.chats c
    WHERE c.group_id=$1 AND c.node_id=ANY($2) AND c.subagent IS NULL AND c.fingerprint<>''
      AND NOT EXISTS (SELECT 1 FROM mash.tombstones t
                      WHERE (t.group_id,t.node_id,t.chat_id)=(c.group_id,c.node_id,c.id))
      AND NOT mash.annotation_excluded(c.group_id,c.node_id,c.id,c.provider,c.repository,
                                       c.main_project,c.project)
      AND NOT EXISTS (SELECT 1 FROM mash.annotation_inflight f
                      WHERE (f.group_id,f.node_id,f.chat_id)=(c.group_id,c.node_id,c.id))
      AND NOT EXISTS (SELECT 1 FROM mash.chat_annotations a
                      WHERE (a.group_id,a.node_id,a.chat_id,a.annotator)
                          = (c.group_id,c.node_id,c.id,'chat_facets')
                        AND ((a.input_digest=c.fingerprint
                              AND (a.source='person' OR (a.annotator_version,a.model)=($3,$4)))
                             OR a.written_at>$5))"
    };
}

impl HistoryStore {
    /// What the person decided for the group: nothing until they approve.
    pub async fn background_decided(&self, group: &str) -> Result<Decided, AppError> {
        let row: Option<DecidedRow> = sqlx::query_as(
            "SELECT paused,paused_by,paused_reason,paused_at,approved_version,approved_model,
                    approved_prompt,approved_at
             FROM mash.background_annotation WHERE group_id=$1",
        )
        .bind(group)
        .fetch_optional(&self.pool)
        .await
        .map_err(database)?;
        let Some(row) = row else {
            return Ok(Decided::default());
        };
        Ok(Decided {
            paused: row.paused.then(|| Pause {
                by: row
                    .paused_by
                    .as_deref()
                    .and_then(PausedBy::parse)
                    .unwrap_or(PausedBy::Person),
                reason: row.paused_reason,
                at: row.paused_at.unwrap_or_default(),
            }),
            approved: match (
                row.approved_version,
                row.approved_model,
                row.approved_prompt,
                row.approved_at,
            ) {
                (Some(version), Some(model), Some(prompt_digest), Some(at)) => Some(Approval {
                    annotator_version: u32::try_from(version).unwrap_or(0),
                    model,
                    prompt_digest,
                    at,
                }),
                _ => None,
            },
        })
    }

    /// Pause the group's background work, or resume it with `None`. A
    /// pause the service makes never replaces the person's.
    pub async fn pause_background(
        &self,
        group: &str,
        pause: Option<(PausedBy, Option<&str>)>,
    ) -> Result<(), AppError> {
        let (paused, by, reason) = match pause {
            Some((by, reason)) => (true, Some(by.as_str()), reason),
            None => (false, None, None),
        };
        let reason = reason.map(|reason| reason.chars().take(1000).collect::<String>());
        sqlx::query(
            "INSERT INTO mash.background_annotation(group_id,paused,paused_by,paused_reason,paused_at,updated_at)
             VALUES($1,$2,$3,$4,CASE WHEN $2 THEN $5 END,$5)
             ON CONFLICT (group_id) DO UPDATE SET paused=EXCLUDED.paused,paused_by=EXCLUDED.paused_by,
                 paused_reason=EXCLUDED.paused_reason,paused_at=EXCLUDED.paused_at,updated_at=EXCLUDED.updated_at
             WHERE NOT (mash.background_annotation.paused_by IS NOT DISTINCT FROM 'person'
                        AND EXCLUDED.paused_by IS NOT DISTINCT FROM 'service')",
        )
        .bind(group)
        .bind(paused)
        .bind(by)
        .bind(reason.filter(|reason| !reason.is_empty()))
        .bind(now())
        .execute(&self.pool)
        .await
        .map_err(database)?;
        Ok(())
    }

    /// Record the person's approval of a version.
    pub async fn approve_background(
        &self,
        group: &str,
        version: u32,
        model: &str,
        prompt_digest: &str,
    ) -> Result<(), AppError> {
        sqlx::query(
            "INSERT INTO mash.background_annotation(group_id,approved_version,approved_model,
                 approved_prompt,approved_at,updated_at)
             VALUES($1,$2,$3,$4,$5,$5)
             ON CONFLICT (group_id) DO UPDATE SET approved_version=EXCLUDED.approved_version,
                 approved_model=EXCLUDED.approved_model,approved_prompt=EXCLUDED.approved_prompt,
                 approved_at=EXCLUDED.approved_at,updated_at=EXCLUDED.updated_at",
        )
        .bind(group)
        .bind(i32::try_from(version).unwrap_or(i32::MAX))
        .bind(model)
        .bind(prompt_digest)
        .bind(now())
        .execute(&self.pool)
        .await
        .map_err(database)?;
        Ok(())
    }

    /// The group's exclusions, with the project's name or the chat's title
    /// where the service knows it.
    pub async fn annotation_exclusions(&self, group: &str) -> Result<Vec<Exclusion>, AppError> {
        let rows: Vec<(String, String, String, Option<String>)> = sqlx::query_as(
            "SELECT e.kind,e.node_id,e.value,
                    CASE e.kind
                        WHEN 'chat' THEN (SELECT c.display_title FROM mash.chats c
                                          WHERE (c.group_id,c.node_id,c.id)=(e.group_id,e.node_id,e.value))
                        WHEN 'project' THEN (SELECT l.project_name FROM mash.project_lookup l
                                             WHERE l.group_id=e.group_id AND l.project_key=e.value LIMIT 1)
                    END
             FROM mash.annotation_exclusions e WHERE e.group_id=$1
             ORDER BY e.kind,e.value,e.node_id",
        )
        .bind(group)
        .fetch_all(&self.pool)
        .await
        .map_err(database)?;
        Ok(rows
            .into_iter()
            .filter_map(|(kind, node_id, value, label)| {
                Some(Exclusion {
                    kind: ExclusionKind::parse(&kind)?,
                    node_id,
                    value,
                    label,
                })
            })
            .collect())
    }

    /// Leave something out (`exclude`) or take that back. Repeating either
    /// changes nothing.
    pub async fn change_exclusion(
        &self,
        group: &str,
        exclusion: &Exclusion,
        exclude: bool,
    ) -> Result<(), AppError> {
        let node = match exclusion.kind {
            ExclusionKind::Chat => exclusion.node_id.as_str(),
            ExclusionKind::Project | ExclusionKind::Agent => "",
        };
        let statement = if exclude {
            "INSERT INTO mash.annotation_exclusions(group_id,kind,node_id,value,created_at)
             VALUES($1,$2,$3,$4,$5) ON CONFLICT DO NOTHING"
        } else {
            "DELETE FROM mash.annotation_exclusions
             WHERE group_id=$1 AND kind=$2 AND node_id=$3 AND value=$4 AND $5 IS NOT NULL"
        };
        sqlx::query(statement)
            .bind(group)
            .bind(exclusion.kind.as_str())
            .bind(node)
            .bind(&exclusion.value)
            .bind(now())
            .execute(&self.pool)
            .await
            .map_err(database)?;
        Ok(())
    }

    /// Up to `limit` chats quiet since `quiet_before` that background work
    /// may send next, the most recently active first.
    pub async fn background_candidates(
        &self,
        wanted: &Wanted<'_>,
        limit: i64,
    ) -> Result<Vec<ChatRef>, AppError> {
        let at = now();
        let rows: Vec<(String, String)> = sqlx::query_as(concat!(
            "SELECT node_id,chat_id FROM (",
            backlog!(),
            ") b WHERE b.last<=$6 ORDER BY b.last DESC,b.node_id,b.chat_id LIMIT $7"
        ))
        .bind(wanted.group)
        .bind(wanted.nodes)
        .bind(i32::try_from(wanted.version).unwrap_or(i32::MAX))
        .bind(wanted.model)
        .bind(at - wanted.idle_ms)
        .bind(at - wanted.idle_ms)
        .bind(limit)
        .fetch_all(&self.pool)
        .await
        .map_err(database)?;
        Ok(rows
            .into_iter()
            .map(|(node_id, chat_id)| ChatRef { node_id, chat_id })
            .collect())
    }

    /// Chats background work would annotate now, and those it will once
    /// they are quiet.
    pub async fn background_backlog(&self, wanted: &Wanted<'_>) -> Result<(u64, u64), AppError> {
        let at = now();
        let (ready, active): (i64, i64) = sqlx::query_as(concat!(
            "SELECT count(*) FILTER (WHERE b.last<=$6),count(*) FILTER (WHERE b.last>$6) FROM (",
            backlog!(),
            ") b"
        ))
        .bind(wanted.group)
        .bind(wanted.nodes)
        .bind(i32::try_from(wanted.version).unwrap_or(i32::MAX))
        .bind(wanted.model)
        .bind(at - wanted.idle_ms)
        .bind(at - wanted.idle_ms)
        .fetch_one(&self.pool)
        .await
        .map_err(database)?;
        Ok((
            u64::try_from(ready).unwrap_or(0),
            u64::try_from(active).unwrap_or(0),
        ))
    }

    /// The newest `limit` chats of the backlog, quiet or not: what an
    /// estimate measures.
    pub async fn background_sample(
        &self,
        wanted: &Wanted<'_>,
        limit: i64,
    ) -> Result<Vec<ChatRef>, AppError> {
        let rows: Vec<(String, String)> = sqlx::query_as(concat!(
            "SELECT node_id,chat_id FROM (",
            backlog!(),
            ") b ORDER BY b.last DESC,b.node_id,b.chat_id LIMIT $6"
        ))
        .bind(wanted.group)
        .bind(wanted.nodes)
        .bind(i32::try_from(wanted.version).unwrap_or(i32::MAX))
        .bind(wanted.model)
        .bind(now() - wanted.idle_ms)
        .bind(limit)
        .fetch_all(&self.pool)
        .await
        .map_err(database)?;
        Ok(rows
            .into_iter()
            .map(|(node_id, chat_id)| ChatRef { node_id, chat_id })
            .collect())
    }

    /// Mark a chat as being sent in the background, for the content it has
    /// now; false when it is gone or forgotten.
    pub async fn mark_sending(
        &self,
        group: &str,
        chat: &ChatRef,
        version: u32,
        model: &str,
        prompt_digest: &str,
        run: &str,
    ) -> Result<bool, AppError> {
        let marked = sqlx::query(
            "INSERT INTO mash.annotation_inflight(group_id,node_id,chat_id,fingerprint,annotator_version,
                 model,prompt_digest,run_id,started_at)
             SELECT c.group_id,c.node_id,c.id,c.fingerprint,$4,$5,$6,$7,$8 FROM mash.chats c
             WHERE (c.group_id,c.node_id,c.id)=($1,$2,$3)
               AND NOT EXISTS (SELECT 1 FROM mash.tombstones t
                               WHERE (t.group_id,t.node_id,t.chat_id)=(c.group_id,c.node_id,c.id))
             ON CONFLICT DO NOTHING",
        )
        .bind(group)
        .bind(&chat.node_id)
        .bind(&chat.chat_id)
        .bind(i32::try_from(version).unwrap_or(i32::MAX))
        .bind(model)
        .bind(prompt_digest)
        .bind(run)
        .bind(now())
        .execute(&self.pool)
        .await
        .map_err(database)?;
        Ok(marked.rows_affected() == 1)
    }

    /// The chat is no longer being sent.
    pub async fn clear_sending(&self, group: &str, chat: &ChatRef) -> Result<(), AppError> {
        sqlx::query(
            "DELETE FROM mash.annotation_inflight WHERE group_id=$1 AND node_id=$2 AND chat_id=$3",
        )
        .bind(group)
        .bind(&chat.node_id)
        .bind(&chat.chat_id)
        .execute(&self.pool)
        .await
        .map_err(database)?;
        Ok(())
    }

    /// The chats being sent now, with their titles.
    pub async fn background_sending(&self, group: &str) -> Result<Vec<Sending>, AppError> {
        let rows: Vec<(String, String, Option<String>, i64)> = sqlx::query_as(
            "SELECT f.node_id,f.chat_id,c.display_title,f.started_at
             FROM mash.annotation_inflight f
             LEFT JOIN mash.chats c ON (c.group_id,c.node_id,c.id)=(f.group_id,f.node_id,f.chat_id)
             WHERE f.group_id=$1 ORDER BY f.started_at,f.node_id,f.chat_id",
        )
        .bind(group)
        .fetch_all(&self.pool)
        .await
        .map_err(database)?;
        Ok(rows
            .into_iter()
            .map(|(node_id, chat_id, title, since)| Sending {
                node_id,
                chat_id,
                title,
                since,
            })
            .collect())
    }

    /// Chats a stopped service left marked: their requests may have been
    /// billed, so each is recorded as failed for the content it was being
    /// sent for, never sent again by itself, and unmarked. A chat changed
    /// or forgotten since is only unmarked. Answers how many were recorded.
    pub async fn recover_sending(&self, group: &str) -> Result<u64, AppError> {
        let mut transaction = self.pool.begin().await.map_err(database)?;
        let recorded = sqlx::query(
            "INSERT INTO mash.chat_annotations(group_id,node_id,chat_id,annotator,annotator_version,model,
                 input_digest,prompt_digest,status,reason,source,run_id,written_at)
             SELECT f.group_id,f.node_id,f.chat_id,'chat_facets',f.annotator_version,f.model,
                    f.fingerprint,f.prompt_digest,'failed',
                    'The service stopped while this chat was being annotated in the background; its requests may have been charged, so it is not sent again by itself.',
                    'model',f.run_id,$2
             FROM mash.annotation_inflight f
             JOIN mash.chats c ON (c.group_id,c.node_id,c.id)=(f.group_id,f.node_id,f.chat_id)
             WHERE f.group_id=$1 AND c.fingerprint=f.fingerprint
               AND NOT EXISTS (SELECT 1 FROM mash.tombstones t
                               WHERE (t.group_id,t.node_id,t.chat_id)=(f.group_id,f.node_id,f.chat_id))
             ON CONFLICT DO NOTHING",
        )
        .bind(group)
        .bind(now())
        .execute(&mut *transaction)
        .await
        .map_err(database)?;
        sqlx::query("DELETE FROM mash.annotation_inflight WHERE group_id=$1")
            .bind(group)
            .execute(&mut *transaction)
            .await
            .map_err(database)?;
        transaction.commit().await.map_err(database)?;
        Ok(recorded.rows_affected())
    }
}
