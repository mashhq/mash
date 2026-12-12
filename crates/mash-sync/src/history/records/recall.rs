use super::{
    HistoryStore, Identity, database, now, reading, search_text, validate_scope, validity,
};
use crate::records::encode;
use crate::{
    AppError,
    records::{
        Review, Scope, bounded, bounded_text,
        recall::{Format, Item, Machines, Request, Response, Status},
    },
};
use sqlx::PgConnection;
use std::collections::HashMap;

const CANDIDATES: usize = 256;

/// A record the scan may recall, with what identifies its statement across
/// machines: the same kind and the same lowercased statement. With a query,
/// also its rank in thousandths and the fields the query's words are in.
#[derive(sqlx::FromRow)]
struct Candidate {
    node_id: String,
    id: String,
    kind: String,
    statement_lower: Vec<u8>,
    rank: i32,
    in_statement: bool,
    in_rationale: bool,
    in_quote: bool,
}

type Statement = (String, Vec<u8>);

impl HistoryStore {
    /// This machine's records first, then the group's other machines', each by
    /// score; a statement several machines hold is returned once, naming them.
    pub async fn recall_records(
        &self,
        identity: &Identity,
        request: &Request,
        policy: crate::redaction::Policy,
    ) -> Result<Response, AppError> {
        if request.format == Format::Index {
            return self.recall_index(identity, request, policy).await;
        }
        validate(request)?;
        let mut transaction = self.pool.begin().await.map_err(database)?;
        sqlx::query("SET TRANSACTION ISOLATION LEVEL REPEATABLE READ, READ ONLY")
            .execute(&mut *transaction)
            .await
            .map_err(database)?;
        let timestamp = now()?;
        // The scope's project, when it names one: its records were saved
        // under any of its addresses and folders.
        let named =
            crate::history::projects::of_scope(&mut transaction, identity, &request.scope).await?;
        let project = named.as_ref();
        // A query of punctuation alone names no word, so it finds nothing.
        let words = request.query.as_deref().map(search_text::query);
        let mut found = match &words {
            Some(None) => Vec::new(),
            Some(Some(words)) => {
                let words = Some(words);
                candidates(
                    &mut transaction,
                    identity,
                    request,
                    words,
                    timestamp,
                    project,
                )
                .await?
            }
            None => {
                candidates(
                    &mut transaction,
                    identity,
                    request,
                    None,
                    timestamp,
                    project,
                )
                .await?
            }
        };
        let scan_limited = found.len() > CANDIDATES;
        found.truncate(CANDIDATES);
        let scanned = found.len();
        let mut items = Vec::new();
        for candidate in found {
            let item = assess(
                &mut transaction,
                identity,
                &candidate,
                request,
                words.is_some(),
                timestamp,
                policy,
            );
            if let Some(item) = item.await? {
                items.push(((candidate.kind, candidate.statement_lower), item));
            }
        }
        items.sort_by(|(_, a), (_, b)| {
            let local = |item: &Item| item.node_id.as_deref() != Some(identity.node_id.as_str());
            (a.status != Status::Current || a.conflicted)
                .cmp(&(b.status != Status::Current || b.conflicted))
                .then_with(|| local(a).cmp(&local(b)))
                .then_with(|| b.score.cmp(&a.score))
                .then_with(|| a.node_id.cmp(&b.node_id))
                .then_with(|| a.id.cmp(&b.id))
        });
        let limit = request.limit.unwrap_or(8);
        let mut items = collapse(items);
        items.truncate(limit + 1);
        for item in &mut items {
            let owner = Identity {
                node_id: item.node_id.clone().unwrap_or_default(),
                ..identity.clone()
            };
            (item.valid_from, item.valid_until) = validity::span(
                &mut transaction,
                &owner,
                &item.id,
                item.revision,
                &item.body,
            )
            .await?;
            item.agent = validity::agent(&mut transaction, &owner, &item.id).await?;
        }
        transaction.commit().await.map_err(database)?;
        let response = Response {
            records: Vec::new(),
            scanned,
            scan_limited,
            truncated: false,
            local_node: Some(identity.node_id.clone()),
            index: None,
            project: named.map(|project| project.reference),
        };
        fit(response, items, limit, request.byte_budget.unwrap_or(6000))
    }
}

/// The recall item for one candidate, or none when the request leaves it out.
async fn assess(
    connection: &mut PgConnection,
    identity: &Identity,
    candidate: &Candidate,
    request: &Request,
    ranked: bool,
    timestamp: i64,
    policy: crate::redaction::Policy,
) -> Result<Option<Item>, AppError> {
    let owner = &Identity {
        node_id: candidate.node_id.clone(),
        ..identity.clone()
    };
    let id = candidate.id.clone();
    let mut record = reading::read(
        connection,
        owner,
        &crate::records::Get {
            id: id.clone(),
            ..Default::default()
        },
    )
    .await?;
    record.redact(policy);
    let Some(revision) = record.revisions.into_iter().next() else {
        return Ok(None);
    };
    // A superseded or withdrawn candidate no longer proposes anything.
    let status = if !revision.evidence_current {
        Status::StaleEvidence
    } else if validity::ended(&revision.body.details) {
        Status::Inactive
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
        return Ok(None);
    }
    if let Some(file) = &request.file {
        let mut text = format!("{}\n{}", revision.body.statement, revision.body.rationale);
        for evidence in &revision.evidence {
            text.push('\n');
            text.push_str(&evidence.quote);
        }
        if !mentions_file(&text, file) {
            return Ok(None);
        }
    }
    let last_confirmed_at = revision
        .confirmation_history
        .iter()
        .map(|confirmation| confirmation.confirmed_at)
        .max();
    // A query's rank already holds its recency, as at most a tenth of it.
    let age_days = timestamp.saturating_sub(revision.recorded_at).max(0) / 86_400_000;
    let relevance = match age_days {
        _ if ranked => u32::try_from(candidate.rank).unwrap_or(0),
        0..=7 => 8,
        8..=30 => 4,
        31..=90 => 2,
        _ => 0,
    };
    Ok(Some(Item {
        node_id: Some(owner.node_id.clone()),
        also_on: Vec::new(),
        id,
        owner: record.owner,
        scope: record.scope,
        revision: revision.revision,
        body: revision.body,
        status,
        conflicted: record.conflicted,
        confirmations: revision.confirmations,
        last_confirmed_at,
        score: relevance + revision.confirmations.min(8) * 2,
        valid_from: None,
        valid_until: None,
        agent: None,
        matched: search_text::fields(
            candidate.in_statement,
            candidate.in_rationale,
            candidate.in_quote,
        ),
    }))
}

/// One item per statement, in ranked order: the first machine's record stands
/// for the others, which it names. Differing statements are never merged.
fn collapse(items: Vec<(Statement, Item)>) -> Vec<Item> {
    let mut kept: Vec<Item> = Vec::new();
    let mut seen: HashMap<Statement, usize> = HashMap::new();
    for (statement, item) in items {
        let Some(&at) = seen.get(&statement) else {
            seen.insert(statement, kept.len());
            kept.push(item);
            continue;
        };
        let first = &mut kept[at];
        if let Some(node) = item.node_id
            && first.node_id.as_ref() != Some(&node)
            && !first.also_on.contains(&node)
        {
            first.also_on.push(node);
        }
    }
    for item in &mut kept {
        item.also_on.sort();
    }
    kept
}

/// The scope's records: newest first without a query, and with one the best
/// ranked of those holding any of its words, so an old record that answers the
/// query is not cut off by newer ones that do not.
async fn candidates(
    connection: &mut PgConnection,
    identity: &Identity,
    request: &Request,
    words: Option<&search_text::Query>,
    timestamp: i64,
    project: Option<&crate::history::projects::Scoped>,
) -> Result<Vec<Candidate>, AppError> {
    // Paths and chats name one machine; a repository or the person does not.
    let group = request.machines == Machines::Group;
    // A project's records come from wherever they were saved.
    let shared = group
        && (project.is_some()
            || matches!(request.scope, Scope::Repository { .. } | Scope::Personal));
    let sql = format!(
        "SELECT r.node_id,r.id,r.kind,v.statement_lower,coalesce(round({score}*1000)::int4,0) AS rank,{statement} AS in_statement,{rationale} AS in_rationale,{quote} AS in_quote FROM mash.records r JOIN mash.record_revisions v ON v.group_id=r.group_id AND v.node_id=r.node_id AND v.record_id=r.id AND v.revision=r.revision WHERE r.group_id=$1 AND NOT r.forgotten AND (((r.scope=$3 OR ($10::text IS NOT NULL AND r.project_id=$10 AND r.scope NOT LIKE '{{_kind_:_chat_%')) AND (r.node_id=$2 OR ($6 AND ($11 OR r.scope NOT LIKE '{{_kind_:_local_project_%')))) OR ($4 AND r.scope=$5 AND (r.node_id=$2 OR $7))) AND ($8::text IS NULL OR v.search_text@@to_tsquery('pg_catalog.simple'::regconfig,$8)) ORDER BY rank DESC,r.node_id<>$2,v.recorded_at DESC,r.node_id,r.id LIMIT 257",
        score = search_text::score(8, 9),
        statement = search_text::matches('a', 8),
        rationale = search_text::matches('b', 8),
        quote = search_text::matches('c', 8),
    );
    sqlx::query_as(sqlx::AssertSqlSafe(sql))
        .bind(&identity.group_id)
        .bind(&identity.node_id)
        .bind(encode(&request.scope)?)
        .bind(request.include_personal)
        .bind(encode(&Scope::Personal)?)
        .bind(shared)
        .bind(group)
        .bind(words.map(|words| words.any.as_str()))
        .bind(timestamp)
        .bind(project.map(|project| project.reference.id.as_str()))
        .bind(project.is_some_and(|project| project.folders_travel))
        .fetch_all(connection)
        .await
        .map_err(database)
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
    mut response: Response,
    items: Vec<Item>,
    limit: usize,
    budget: usize,
) -> Result<Response, AppError> {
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
