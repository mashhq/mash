use super::{AppError, HistoryStore, Identity, database, records};
use records::{
    Scope,
    capture::{Policy, Request, Response, Task},
    extraction::Inspect,
};

#[derive(sqlx::FromRow)]
struct Candidate {
    id: String,
    #[sqlx(try_from = "crate::history::value::OptionalUtf8")]
    repository: Option<String>,
    #[sqlx(try_from = "crate::history::value::OptionalUtf8")]
    project: Option<String>,
    fingerprint: String,
}

impl Candidate {
    fn task(self) -> Task {
        let scope = if let Some(identity) = self.repository.filter(|value| !value.is_empty()) {
            Scope::Repository { identity }
        } else if let Some(path) = self
            .project
            .filter(|value| std::path::Path::new(value).is_absolute())
        {
            Scope::LocalProject { path }
        } else {
            Scope::Chat {
                id: self.id.clone(),
            }
        };
        Task {
            chat_id: self.id,
            scope,
            source_fingerprint: self.fingerprint,
        }
    }
}

impl HistoryStore {
    pub async fn record_capture(
        &self,
        identity: &Identity,
        policy: &Policy,
        request: &Request,
    ) -> Result<Response, AppError> {
        if request.offset > 100_000 {
            return Err(AppError::usage("capture offset must be at most 100000"));
        }
        if let Some(session) = &request.session_id {
            records::bounded(session, 512, "capture session ID")?;
        }
        let mut response = Response {
            enabled: policy.enabled,
            backfill_since: policy.backfill_since,
            current: None,
            backfill: None,
            next_offset: None,
            scan_limited: false,
        };
        if !policy.enabled {
            return Ok(response);
        }
        let mut transaction = self.pool.begin().await.map_err(database)?;
        sqlx::query("SET TRANSACTION ISOLATION LEVEL REPEATABLE READ, READ ONLY")
            .execute(&mut *transaction)
            .await
            .map_err(database)?;
        if let Some(session) = &request.session_id {
            let tasks=sqlx::query_as::<_,Candidate>("SELECT id,repository,project,fingerprint FROM mash.chats WHERE group_id=$1 AND node_id=$2 AND (id=$3 OR source_session=$3) ORDER BY id LIMIT 2")
                .bind(&identity.group_id).bind(&identity.node_id).bind(session).fetch_all(&mut *transaction).await.map_err(database)?;
            if tasks.len() > 1 {
                return Err(AppError::usage(
                    "capture session matches multiple chats; specify its canonical chat ID",
                ));
            }
            response.current = tasks.into_iter().next().map(Candidate::task);
        }
        if let Some(since) = policy.backfill_since.filter(|_| request.backfill) {
            let mut candidates=sqlx::query_as::<_,Candidate>("SELECT id,repository,project,fingerprint FROM mash.chats WHERE group_id=$1 AND node_id=$2 AND coalesce(updated_at,created_at,0)>=$3 AND ($4::text IS NULL OR (id<>$4 AND coalesce(source_session,'')<>$4)) ORDER BY coalesce(updated_at,created_at,0),id LIMIT 101 OFFSET $5")
                .bind(&identity.group_id).bind(&identity.node_id).bind(since).bind(&request.session_id).bind(i64::try_from(request.offset).unwrap_or(100_001))
                .fetch_all(&mut *transaction).await.map_err(database)?;
            let more = candidates.len() > 100;
            candidates.truncate(100);
            for (index, candidate) in candidates.into_iter().enumerate() {
                let mut task = candidate.task();
                let checkpoint = super::extraction::checkpoint(
                    &mut transaction,
                    identity,
                    &Inspect {
                        scope: task.scope.clone(),
                        chat_id: task.chat_id.clone(),
                    },
                )
                .await?;
                if !checkpoint.up_to_date {
                    task.source_fingerprint = checkpoint.source_fingerprint;
                    response.backfill = Some(task);
                    response.next_offset = Some((request.offset + index + 1).min(100_000));
                    transaction.commit().await.map_err(database)?;
                    return Ok(response);
                }
            }
            response.scan_limited = more && request.offset + 100 > 100_000;
            response.next_offset = (more && !response.scan_limited).then_some(request.offset + 100);
        }
        transaction.commit().await.map_err(database)?;
        Ok(response)
    }
}
