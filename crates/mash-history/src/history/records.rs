use super::{HistoryStore, database};
use crate::{AppError, records, shared::server::Identity};
use sqlx::PgConnection;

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
mod likeness;
mod listing;
#[cfg(test)]
mod lock_tests;
mod matches;
mod moving;
#[cfg(test)]
mod moving_review_tests;
#[cfg(test)]
mod moving_tests;
pub(super) mod mutation;
#[cfg(test)]
mod nul_tests;
mod queue;
#[cfg(test)]
mod queue_tests;
mod reading;
mod reads;
mod recall;
#[cfg(test)]
mod recall_group_tests;
mod recall_index;
mod relations;
mod review;
#[cfg(test)]
mod review_tests;
mod revisions;
mod search_text;
#[cfg(test)]
pub(super) use search_text::refresh as renew_search_key;
#[cfg(test)]
mod search_tests;
mod suggestions;
#[cfg(test)]
pub(super) mod tests;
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
        let resolved;
        let request = if records::recall::index::is_key(&request.id) {
            resolved = records::Get {
                id: by_key(&mut transaction, identity, &request.id).await?,
                ..request.clone()
            };
            &resolved
        } else {
            request
        };
        let mut record = reading::read(&mut transaction, identity, request).await?;
        validity::stamp(&mut transaction, identity, &mut record).await?;
        super::projects::stamp(&mut transaction, &identity.group_id, &mut [&mut record]).await?;
        if request.reads {
            reads::attach(
                &mut transaction,
                &identity.group_id,
                std::slice::from_mut(&mut record),
                None,
            )
            .await?;
        }
        transaction.commit().await.map_err(database)?;
        Ok(record)
    }
}

/// The ID of the machine's one live record whose digest starts with `key`,
/// the short form an index line shows. A key no record has is passed on, to
/// be refused as any unknown ID is; one several have is refused.
async fn by_key(
    connection: &mut PgConnection,
    identity: &Identity,
    key: &str,
) -> Result<String, AppError> {
    let found: Vec<String> = sqlx::query_scalar("SELECT id FROM mash.records WHERE group_id=$1 AND node_id=$2 AND NOT forgotten AND starts_with(split_part(id,'/',3),$3) ORDER BY id LIMIT 2")
        .bind(&identity.group_id).bind(&identity.node_id).bind(key)
        .fetch_all(connection).await.map_err(database)?;
    match found.as_slice() {
        [id] => Ok(id.clone()),
        [] => Ok(key.to_owned()),
        _ => Err(AppError::usage(
            "several records start with that key; pass the record's whole ID",
        )),
    }
}

async fn conflicted(
    connection: &mut PgConnection,
    identity: &Identity,
    id: &str,
) -> Result<bool, AppError> {
    sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM mash.record_links l JOIN mash.records a ON a.group_id=l.group_id AND a.node_id=l.node_id AND a.id=l.source_id JOIN mash.records b ON b.group_id=l.group_id AND b.node_id=l.node_id AND b.id=l.target_id JOIN mash.record_revisions av ON av.group_id=a.group_id AND av.node_id=a.node_id AND av.record_id=a.id AND av.revision=a.revision JOIN mash.record_revisions bv ON bv.group_id=b.group_id AND bv.node_id=b.node_id AND bv.record_id=b.id AND bv.revision=b.revision WHERE l.group_id=$1 AND l.node_id=$2 AND l.relation='contradicts' AND (a.id=$3 OR b.id=$3) AND NOT a.forgotten AND NOT b.forgotten AND NOT EXISTS(SELECT 1 FROM mash.record_reviews d WHERE d.group_id=a.group_id AND d.node_id=a.node_id AND d.record_id=a.id AND d.revision=a.revision AND d.action='both_hold' AND d.related_node IS NULL AND d.related_id=b.id AND d.related_revision=b.revision) AND mash.effective_body(av)->>'review'='established' AND mash.effective_body(bv)->>'review'='established' AND mash.effective_body(av)->'details'->>'state' IN ('accepted','active') AND mash.effective_body(bv)->'details'->>'state' IN ('accepted','active') AND coalesce((mash.effective_body(av)->>'effective_at')::bigint,$4)<=$4 AND coalesce((mash.effective_body(bv)->>'effective_at')::bigint,$4)<=$4)")
        .bind(&identity.group_id).bind(&identity.node_id).bind(id).bind(now()?).fetch_one(connection).await.map_err(database)
}
