use super::{AppError, HistoryStore, Identity, database, records};
use records::matches::{Match, Request, Response};
use std::collections::BTreeSet;

impl HistoryStore {
    pub async fn record_matches(
        &self,
        identity: &Identity,
        request: &Request,
        policy: crate::redaction::Policy,
    ) -> Result<Response, AppError> {
        super::validate_scope(&request.scope)?;
        request.body.validate()?;
        request.body.check_text()?;
        let mut transaction = self.pool.begin().await.map_err(database)?;
        sqlx::query("SET TRANSACTION ISOLATION LEVEL REPEATABLE READ, READ ONLY")
            .execute(&mut *transaction)
            .await
            .map_err(database)?;
        // Every machine of the group, this one's first. The same scope is the
        // same stored scope until projects say otherwise.
        let mut ids:Vec<(String,String)>=sqlx::query_as("SELECT r.node_id,r.id FROM mash.records r JOIN mash.record_revisions v ON v.group_id=r.group_id AND v.node_id=r.node_id AND v.record_id=r.id AND v.revision=r.revision WHERE r.group_id=$1 AND NOT r.forgotten AND r.scope=$3 AND r.kind=$4 ORDER BY r.node_id<>$2,v.recorded_at DESC,r.node_id,r.id LIMIT 257")
            .bind(&identity.group_id).bind(&identity.node_id).bind(records::encode(&request.scope)?).bind(request.body.details.kind()).fetch_all(&mut *transaction).await.map_err(database)?;
        let scan_limited = ids.len() > 256;
        ids.truncate(256);
        let mut wanted = request.body.clone();
        wanted.redact(policy);
        let words = words(&wanted.statement);
        let timestamp = super::now()?;
        let mut suggestions = Vec::new();
        for (node_id, id) in ids {
            let owner = Identity {
                node_id: node_id.clone(),
                ..identity.clone()
            };
            let mut record = super::reading::read(
                &mut transaction,
                &owner,
                &records::Get {
                    id: id.clone(),
                    ..Default::default()
                },
            )
            .await?;
            let is_exact = record
                .revisions
                .first()
                .is_some_and(|revision| exact(&revision.body, &request.body));
            record.redact(policy);
            let Some(revision) = record.revisions.into_iter().next() else {
                continue;
            };
            let other = self::words(&revision.body.statement);
            let percent = u32::try_from(
                words.intersection(&other).count() * 100 / words.union(&other).count().max(1),
            )
            .unwrap_or(0);
            if !is_exact && percent < 50 {
                continue;
            }
            suggestions.push(Match {
                node_id,
                id,
                revision: record.current_revision,
                statement: revision.body.statement.clone(),
                exact: is_exact,
                current: revision.body.applies_at(timestamp),
                review: revision.body.review,
                evidence_current: revision.evidence_current,
                overlap_percent: percent,
            });
        }
        transaction.commit().await.map_err(database)?;
        suggestions.sort_by(|a, b| {
            b.exact
                .cmp(&a.exact)
                .then_with(|| b.overlap_percent.cmp(&a.overlap_percent))
                .then_with(|| (&a.node_id, &a.id).cmp(&(&b.node_id, &b.id)))
        });
        let truncated = suggestions.len() > 8;
        suggestions.truncate(8);
        Ok(Response {
            suggestions,
            scan_limited,
            truncated,
        })
    }
}

fn exact(left: &records::Body, right: &records::Body) -> bool {
    left.statement == right.statement
        && left.rationale == right.rationale
        && left.review == right.review
        && left.details == right.details
        && left.effective_at == right.effective_at
}

fn words(statement: &str) -> BTreeSet<String> {
    statement
        .split(|c: char| !c.is_alphanumeric())
        .filter(|word| !word.is_empty())
        .map(str::to_lowercase)
        .collect()
}
