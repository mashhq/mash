use super::{HistoryStore, database};
use crate::{AppError, records, shared::server::Identity};
use sqlx::{PgConnection, types::Json};

mod capture;
mod changes;
#[cfg(test)]
mod concurrency_tests;
#[cfg(test)]
mod continuity_tests;
mod evidence;
mod extraction;
#[cfg(test)]
mod extraction_tests;
mod matches;
pub(super) mod mutation;
#[cfg(test)]
mod nul_tests;
mod reading;
mod recall;
#[cfg(test)]
mod recall_group_tests;
mod relations;
mod revisions;
#[cfg(test)]
mod tests;
mod validity;
#[cfg(test)]
mod validity_tests;

pub(super) fn now() -> Result<i64, AppError> {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .ok()
        .and_then(|duration| i64::try_from(duration.as_millis()).ok())
        .ok_or_else(|| AppError::internal("system time is out of range"))
}

pub(super) fn validate_scope(scope: &records::Scope) -> Result<(), AppError> {
    match scope {
        records::Scope::Personal => Ok(()),
        records::Scope::Repository { identity } => {
            records::bounded_text(identity, 2048, "repository identity")
        }
        records::Scope::LocalProject { path } => {
            records::bounded_text(path, 4096, "project path")?;
            if !std::path::Path::new(path).is_absolute() {
                return Err(AppError::usage("local project path must be absolute"));
            }
            Ok(())
        }
        records::Scope::Chat { id } => records::bounded(id, 512, "chat ID"),
    }
}

impl HistoryStore {
    pub async fn get_record(
        &self,
        identity: &Identity,
        request: &records::Get,
    ) -> Result<records::Record, AppError> {
        let mut transaction = self.pool.begin().await.map_err(database)?;
        sqlx::query("SET TRANSACTION ISOLATION LEVEL REPEATABLE READ, READ ONLY")
            .execute(&mut *transaction)
            .await
            .map_err(database)?;
        let mut record = reading::read(&mut transaction, identity, request).await?;
        validity::stamp(&mut transaction, identity, &mut record).await?;
        transaction.commit().await.map_err(database)?;
        Ok(record)
    }

    /// One ordered page across the group, optionally restricted to one machine.
    pub async fn list_records(
        &self,
        identity: &Identity,
        request: &records::List,
    ) -> Result<records::Page, AppError> {
        let limit = request.limit.unwrap_or(20);
        if !(1..=100).contains(&limit) || request.offset > 100_000 || request.cursor.is_some() {
            return Err(AppError::usage(
                "record limit must be 1..100 and offset at most 100000",
            ));
        }
        if let Some(scope) = &request.scope {
            validate_scope(scope)?;
        }
        if let Some(query) = &request.query {
            records::bounded_text(query, 1024, "record query")?;
        }
        if let Some(chat) = &request.chat {
            records::bounded(chat, 512, "record chat ID")?;
        }
        if request.as_of.is_some_and(|at| at < 0) {
            return Err(AppError::usage("as_of must be a time in Unix milliseconds"));
        }
        let mut transaction = self.pool.begin().await.map_err(database)?;
        sqlx::query("SET TRANSACTION ISOLATION LEVEL REPEATABLE READ, READ ONLY")
            .execute(&mut *transaction)
            .await
            .map_err(database)?;
        let ids: Vec<(String, String)> = sqlx::query_as("SELECT r.node_id,r.id FROM mash.records r JOIN mash.record_revisions v ON v.group_id=r.group_id AND v.node_id=r.node_id AND v.record_id=r.id AND v.revision=r.revision WHERE r.group_id=$1 AND NOT r.forgotten AND ($2::text IS NULL OR r.node_id=$2) AND ($3::text IS NULL OR r.scope=$3) AND ($4::text[] IS NULL OR position((SELECT string_agg(convert_to(lower(part),'UTF8'),decode('00','hex') ORDER BY ordinal) FROM unnest($4::text[]) WITH ORDINALITY AS parts(part,ordinal)) IN v.statement_lower)>0) AND ($5::jsonb IS NULL OR r.kind=$5 #>> '{}') AND ($6::jsonb IS NULL OR v.display_body->'details'->>'state'=$6 #>> '{}') AND ($7::jsonb IS NULL OR v.display_body->>'review'=$7 #>> '{}') AND ($8::text IS NULL OR EXISTS(SELECT 1 FROM mash.record_evidence e WHERE e.group_id=r.group_id AND e.node_id=r.node_id AND e.record_id=r.id AND e.chat_id=$8)) AND ($11::jsonb IS NULL OR (SELECT c.provider FROM mash.record_evidence e JOIN mash.chats c ON c.group_id=e.group_id AND c.node_id=e.node_id AND c.id=e.chat_id WHERE e.group_id=r.group_id AND e.node_id=r.node_id AND e.record_id=r.id AND e.revision=1 ORDER BY coalesce(e.purpose='endorsement',false) DESC,e.position LIMIT 1)=$11 #>> '{}') ORDER BY v.recorded_at DESC,r.node_id,r.id LIMIT $9 OFFSET $10")
            .bind(&identity.group_id).bind(&request.node_id).bind(request.scope.as_ref().map(records::encode).transpose()?)
            .bind(request.query.as_ref().map(|query| query.split('\0').collect::<Vec<_>>())).bind(request.kind.map(Json)).bind(request.state.map(Json)).bind(request.review.map(Json))
            .bind(&request.chat).bind(i64::try_from(limit+1).unwrap_or(101)).bind(i64::try_from(request.offset).unwrap_or(100_001)).bind(request.agent.map(Json))
            .fetch_all(&mut *transaction).await.map_err(database)?;
        let mut next_offset = (ids.len() > limit).then_some(request.offset + limit);
        let mut found = Vec::new();
        let mut bytes = 0;
        let timestamp = now()?;
        for (position, (node, id)) in ids.into_iter().take(limit).enumerate() {
            let scope = Identity {
                node_id: node,
                ..identity.clone()
            };
            let get = records::Get {
                id,
                ..Default::default()
            };
            let mut record = reading::read(&mut transaction, &scope, &get).await?;
            // At a past time a record since superseded or withdrawn still held.
            let in_use = |body: &records::Body| match request.as_of {
                Some(_) => body.details.current() || validity::ended(&body.details),
                None => body.applies_at(timestamp),
            };
            if !request.include_inactive
                && !record.revisions.first().is_some_and(|revision| {
                    revision.body.review == records::Review::Established
                        && in_use(&revision.body)
                        && revision.evidence_current
                })
            {
                continue;
            }
            validity::stamp(&mut transaction, &scope, &mut record).await?;
            if request
                .as_of
                .is_some_and(|at| !validity::held(record.valid_from, record.valid_until, at))
            {
                continue;
            }
            let size = records::encode(&record)?.len();
            if bytes + size > 28 * 1024 * 1024 && !found.is_empty() {
                next_offset = Some(request.offset + position);
                break;
            }
            bytes += size;
            found.push(record);
        }
        transaction.commit().await.map_err(database)?;
        Ok(records::Page {
            records: found,
            next_offset,
            next_cursor: None,
        })
    }
}

async fn conflicted(
    connection: &mut PgConnection,
    identity: &Identity,
    id: &str,
) -> Result<bool, AppError> {
    sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM mash.record_links l JOIN mash.records a ON a.group_id=l.group_id AND a.node_id=l.node_id AND a.id=l.source_id JOIN mash.records b ON b.group_id=l.group_id AND b.node_id=l.node_id AND b.id=l.target_id JOIN mash.record_revisions av ON av.group_id=a.group_id AND av.node_id=a.node_id AND av.record_id=a.id AND av.revision=a.revision JOIN mash.record_revisions bv ON bv.group_id=b.group_id AND bv.node_id=b.node_id AND bv.record_id=b.id AND bv.revision=b.revision WHERE l.group_id=$1 AND l.node_id=$2 AND l.relation='contradicts' AND (a.id=$3 OR b.id=$3) AND NOT a.forgotten AND NOT b.forgotten AND av.display_body->>'review'='established' AND bv.display_body->>'review'='established' AND av.display_body->'details'->>'state' IN ('accepted','active') AND bv.display_body->'details'->>'state' IN ('accepted','active') AND coalesce((av.display_body->>'effective_at')::bigint,$4)<=$4 AND coalesce((bv.display_body->>'effective_at')::bigint,$4)<=$4)")
        .bind(&identity.group_id).bind(&identity.node_id).bind(id).bind(now()?).fetch_one(connection).await.map_err(database)
}
