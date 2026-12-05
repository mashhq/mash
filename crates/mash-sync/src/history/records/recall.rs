use super::{HistoryStore, Identity, database, now, reading, validate_scope};
use crate::records::encode;
use crate::{
    AppError,
    records::{
        Review, Scope, bounded, bounded_text,
        recall::{Item, Request, Response, Status},
    },
};
use sqlx::PgConnection;

const CANDIDATES: usize = 256;

impl HistoryStore {
    pub async fn recall_records(
        &self,
        identity: &Identity,
        request: &Request,
        policy: crate::redaction::Policy,
    ) -> Result<Response, AppError> {
        validate(request)?;
        let mut transaction = self.pool.begin().await.map_err(database)?;
        sqlx::query("SET TRANSACTION ISOLATION LEVEL REPEATABLE READ, READ ONLY")
            .execute(&mut *transaction)
            .await
            .map_err(database)?;
        let mut ids = candidates(&mut transaction, identity, request).await?;
        let scan_limited = ids.len() > CANDIDATES;
        ids.truncate(CANDIDATES);
        let scanned = ids.len();
        let timestamp = now()?;
        let terms = terms(request.query.as_deref().unwrap_or_default());
        let mut items = Vec::new();
        for id in ids {
            let mut record = reading::read(
                &mut transaction,
                identity,
                &crate::records::Get {
                    id: id.clone(),
                    ..Default::default()
                },
            )
            .await?;
            record.redact(policy);
            let Some(revision) = record.revisions.into_iter().next() else {
                continue;
            };
            let status = if !revision.evidence_current {
                Status::StaleEvidence
            } else if revision.body.review == Review::Candidate {
                Status::Candidate
            } else if !revision.body.applies_at(timestamp) {
                Status::Inactive
            } else {
                Status::Current
            };
            // Candidates are labeled and follow current records. Stale, inactive
            // and contested records need a deliberate review request.
            let review_only =
                matches!(status, Status::StaleEvidence | Status::Inactive) || record.conflicted;
            if review_only && !request.include_review {
                continue;
            }
            let mut text = format!("{}\n{}", revision.body.statement, revision.body.rationale);
            for evidence in &revision.evidence {
                text.push('\n');
                text.push_str(&evidence.quote);
            }
            if request
                .file
                .as_ref()
                .is_some_and(|file| !mentions_file(&text, file))
            {
                continue;
            }
            let text = text.to_lowercase();
            let matches = terms
                .iter()
                .filter(|term| text.contains(term.as_str()))
                .count();
            if !terms.is_empty() && matches == 0 {
                continue;
            }
            let last_confirmed_at: Option<i64> = sqlx::query_scalar("SELECT max(confirmed_at) FROM mash.record_confirmations WHERE group_id=$1 AND node_id=$2 AND record_id=$3 AND revision=$4")
                .bind(&identity.group_id).bind(&identity.node_id).bind(&id).bind(revision.revision).fetch_one(&mut *transaction).await.map_err(database)?;
            let age_days = timestamp.saturating_sub(revision.recorded_at).max(0) / 86_400_000;
            let recency = match age_days {
                0..=7 => 8,
                8..=30 => 4,
                31..=90 => 2,
                _ => 0,
            };
            let relevance = u32::try_from(matches).unwrap_or(16) * 16;
            items.push(Item {
                id,
                owner: record.owner,
                scope: record.scope,
                revision: revision.revision,
                body: revision.body,
                status,
                conflicted: record.conflicted,
                confirmations: revision.confirmations,
                last_confirmed_at,
                score: relevance + revision.confirmations.min(8) * 2 + recency,
            });
        }
        transaction.commit().await.map_err(database)?;
        items.sort_by(|a, b| {
            (a.status != Status::Current || a.conflicted)
                .cmp(&(b.status != Status::Current || b.conflicted))
                .then_with(|| b.score.cmp(&a.score))
                .then_with(|| a.id.cmp(&b.id))
        });
        fit(
            items,
            scanned,
            scan_limited,
            request.limit.unwrap_or(8),
            request.byte_budget.unwrap_or(6000),
        )
    }
}

async fn candidates(
    connection: &mut PgConnection,
    identity: &Identity,
    request: &Request,
) -> Result<Vec<String>, AppError> {
    sqlx::query_scalar("SELECT r.id FROM mash.records r JOIN mash.record_revisions v ON v.group_id=r.group_id AND v.node_id=r.node_id AND v.record_id=r.id AND v.revision=r.revision WHERE r.group_id=$1 AND r.node_id=$2 AND NOT r.forgotten AND (r.scope=$3 OR ($4 AND r.scope=$5)) ORDER BY v.recorded_at DESC,r.id LIMIT 257")
        .bind(&identity.group_id).bind(&identity.node_id).bind(encode(&request.scope)?).bind(request.include_personal).bind(encode(&Scope::Personal)?)
        .fetch_all(connection).await.map_err(database)
}

fn validate(request: &Request) -> Result<(), AppError> {
    validate_scope(&request.scope)?;
    if !(1..=20).contains(&request.limit.unwrap_or(8))
        || !(1024..=32768).contains(&request.byte_budget.unwrap_or(6000))
    {
        return Err(AppError::usage(
            "recall limit must be 1..20 and byte_budget 1024..32768",
        ));
    }
    if let Some(query) = &request.query {
        bounded_text(query, 1024, "recall query")?;
    }
    if let Some(file) = &request.file {
        bounded(file, 2048, "recall file")?;
        if !matches!(
            request.scope,
            Scope::Repository { .. } | Scope::LocalProject { .. }
        ) || request.include_personal
            || file.starts_with('/')
            || file.contains(['\\', ':'])
            || file.split('/').any(|part| matches!(part, "" | "." | ".."))
        {
            return Err(AppError::usage(
                "file recall requires an exact project-relative path and repository or local_project scope, without include_personal",
            ));
        }
    }
    Ok(())
}

fn terms(query: &str) -> Vec<String> {
    let mut terms = query
        .split_whitespace()
        .map(str::to_lowercase)
        .take(16)
        .collect::<Vec<_>>();
    terms.sort();
    terms.dedup();
    terms
}

fn mentions_file(text: &str, file: &str) -> bool {
    let path_character = |c: char| c.is_alphanumeric() || matches!(c, '/' | '\\' | '.' | '_' | '-');
    text.match_indices(file).any(|(start, _)| {
        text[..start]
            .chars()
            .next_back()
            .is_none_or(|c| !path_character(c))
            && text[start + file.len()..]
                .chars()
                .next()
                .is_none_or(|c| !path_character(c))
    })
}

fn fit(
    items: Vec<Item>,
    scanned: usize,
    scan_limited: bool,
    limit: usize,
    budget: usize,
) -> Result<Response, AppError> {
    let mut response = Response {
        records: Vec::new(),
        scanned,
        scan_limited,
        truncated: false,
    };
    for item in items {
        if response.records.len() == limit {
            response.truncated = true;
            break;
        }
        response.records.push(item);
        // Include the whole JSON packet, not just prose; reserve the larger false spelling.
        if encode(&response)?.len() > budget {
            response.records.pop();
            response.truncated = true;
        }
    }
    Ok(response)
}
