//! The session-start index: established records in force for one scope and
//! the person, one short line each, within a line and byte budget.
use super::{HistoryStore, Identity, database, now, reading, validate_scope, validity};
use crate::records::encode;
use crate::{
    AppError,
    records::{
        Body, DecidedBy, Details, Get, Kind, Review, Scope,
        recall::{Index, Line, Machines, Request, Response, index},
    },
};
use sqlx::PgConnection;
use std::collections::HashMap;

/// Records read before the budget applies.
const SCAN: usize = 256;

/// A record the index may list, with what identifies its statement across
/// machines: the same kind and the same lowercased statement.
#[derive(sqlx::FromRow)]
struct Candidate {
    node_id: String,
    id: String,
    kind: String,
    statement_lower: Vec<u8>,
}

/// An established record in force, before the budget applies.
struct Entry {
    node_id: String,
    revision: i64,
    body: Body,
    line: Line,
}

enum Assessed {
    Listed(Box<Entry>),
    /// Unconfirmed, resting on changed evidence or contested: never listed.
    NeedsReview,
    /// No longer or not yet in force.
    Out,
}

impl HistoryStore {
    /// The requested scope's records before personal ones, each newest first.
    /// A statement several machines hold is listed once, as this machine's
    /// when it holds one.
    pub(super) async fn recall_index(
        &self,
        identity: &Identity,
        request: &Request,
        policy: crate::redaction::Policy,
    ) -> Result<Response, AppError> {
        validate(request)?;
        let limit = request.limit.unwrap_or(index::LINES);
        let mut transaction = self.pool.begin().await.map_err(database)?;
        sqlx::query("SET TRANSACTION ISOLATION LEVEL REPEATABLE READ, READ ONLY")
            .execute(&mut *transaction)
            .await
            .map_err(database)?;
        let project =
            crate::history::projects::of_scope(&mut transaction, identity, &request.scope).await?;
        let mut found = candidates(&mut transaction, identity, request, project.as_ref()).await?;
        let scan_limited = found.len() > SCAN;
        found.truncate(SCAN);
        let scanned = found.len();
        let timestamp = now()?;
        let mut listed = Index {
            budget: request.byte_budget.unwrap_or(index::BYTES),
            ..Index::default()
        };
        let mut entries: Vec<Entry> = Vec::new();
        let mut seen: HashMap<(String, Vec<u8>), usize> = HashMap::new();
        for candidate in found {
            let owner = Identity {
                node_id: candidate.node_id,
                ..identity.clone()
            };
            let entry =
                match assess(&mut transaction, &owner, candidate.id, timestamp, policy).await? {
                    Assessed::Listed(entry) => *entry,
                    Assessed::NeedsReview => {
                        listed.needs_review += 1;
                        continue;
                    }
                    Assessed::Out => continue,
                };
            match seen.get(&(candidate.kind.clone(), candidate.statement_lower.clone())) {
                // This machine's copy stands for another machine's, in its place.
                Some(&at) if entry.node_id == identity.node_id => entries[at] = entry,
                Some(_) => {}
                None => {
                    seen.insert((candidate.kind, candidate.statement_lower), entries.len());
                    entries.push(entry);
                }
            }
        }
        // The budget keeps a prefix of the order: once a line is left out,
        // nothing after it is listed.
        for mut entry in entries {
            if listed.omitted > 0 || listed.lines.len() == limit {
                listed.omitted += 1;
                continue;
            }
            let owner = Identity {
                node_id: entry.node_id,
                ..identity.clone()
            };
            let (from, _) = validity::span(
                &mut transaction,
                &owner,
                &entry.line.id,
                entry.revision,
                &entry.body,
            )
            .await?;
            entry.line.valid_from = from;
            if owner.node_id != identity.node_id {
                entry.line.node_id = Some(owner.node_id);
            }
            let bytes = entry.line.text().len() + 1;
            if listed.bytes + bytes > listed.budget {
                listed.omitted += 1;
            } else {
                listed.bytes += bytes;
                listed.lines.push(entry.line);
            }
        }
        transaction.commit().await.map_err(database)?;
        Ok(Response {
            records: Vec::new(),
            scanned,
            scan_limited,
            truncated: listed.omitted > 0,
            local_node: Some(identity.node_id.clone()),
            index: Some(listed),
            project: project.map(|project| project.reference),
        })
    }
}

async fn assess(
    connection: &mut PgConnection,
    owner: &Identity,
    id: String,
    timestamp: i64,
    policy: crate::redaction::Policy,
) -> Result<Assessed, AppError> {
    let get = Get {
        id: id.clone(),
        ..Default::default()
    };
    let mut record = reading::read(connection, owner, &get).await?;
    record.redact(policy);
    let Some(revision) = record.revisions.into_iter().next() else {
        return Ok(Assessed::Out);
    };
    let body = revision.body;
    if validity::ended(&body.details) {
        return Ok(Assessed::Out);
    }
    if !revision.evidence_current || record.conflicted || body.review == Review::Candidate {
        return Ok(Assessed::NeedsReview);
    }
    if !body.applies_at(timestamp) {
        return Ok(Assessed::Out);
    }
    let (kind, agent_decided) = match &body.details {
        Details::Decision { decided_by, .. } => (Kind::Decision, *decided_by == DecidedBy::Agent),
        Details::Preference { .. } => (Kind::Preference, false),
        Details::Note { .. } => (Kind::Note, false),
    };
    let mut line = Line::new(id, kind, &body.statement);
    line.agent_decided = agent_decided;
    Ok(Assessed::Listed(Box::new(Entry {
        node_id: owner.node_id.clone(),
        revision: revision.revision,
        body,
        line,
    })))
}

/// The scope's records, then personal ones when asked for, each newest first.
async fn candidates(
    connection: &mut PgConnection,
    identity: &Identity,
    request: &Request,
    project: Option<&crate::history::projects::Scoped>,
) -> Result<Vec<Candidate>, AppError> {
    // Paths and chats name one machine; a repository or the person does not.
    let group = request.machines == Machines::Group;
    // A project's records come from wherever they were saved.
    let shared = group
        && (project.is_some()
            || matches!(request.scope, Scope::Repository { .. } | Scope::Personal));
    sqlx::query_as("SELECT r.node_id,r.id,r.kind,v.statement_lower FROM mash.records r JOIN mash.record_revisions v ON v.group_id=r.group_id AND v.node_id=r.node_id AND v.record_id=r.id AND v.revision=r.revision WHERE r.group_id=$1 AND NOT r.forgotten AND (((r.scope=$3 OR ($8::text IS NOT NULL AND r.project_id=$8 AND r.scope NOT LIKE '{_kind_:_chat_%')) AND (r.node_id=$2 OR ($6 AND ($9 OR r.scope NOT LIKE '{_kind_:_local_project_%')))) OR ($4 AND r.scope=$5 AND (r.node_id=$2 OR $7))) ORDER BY (r.scope=$5 AND $3<>$5),v.recorded_at DESC,r.node_id<>$2,r.node_id,r.id LIMIT 257")
        .bind(&identity.group_id).bind(&identity.node_id).bind(encode(&request.scope)?).bind(request.include_personal).bind(encode(&Scope::Personal)?)
        .bind(shared).bind(group).bind(project.map(|project| project.reference.id.as_str()))
        .bind(project.is_some_and(|project| project.folders_travel))
        .fetch_all(connection).await.map_err(database)
}

fn validate(request: &Request) -> Result<(), AppError> {
    validate_scope(&request.scope)?;
    if request.query.is_some() || request.file.is_some() || request.include_review {
        return Err(AppError::usage(
            "format=index lists established records without a query, file or include_review; use format=records for those",
        ));
    }
    if !(1..=index::MAX_LINES).contains(&request.limit.unwrap_or(index::LINES))
        || !(1024..=index::MAX_BYTES).contains(&request.byte_budget.unwrap_or(index::BYTES))
    {
        return Err(AppError::usage(
            "index limit must be 1..60 and byte_budget 1024..8192",
        ));
    }
    Ok(())
}
