//! Moving records to another scope. A preview reads; a confirm that names
//! the preview's revision writes, in one transaction holding the lock of
//! every machine whose records move, taken in machine order as forgets take
//! them. Each record gains a revision with the same body, saved time,
//! evidence, confirmations and reviews, its new scope, and the scope it
//! moved from. Records another machine saved are written the way the
//! person's reviews are: under that machine's lock, never rewriting a
//! revision it wrote.
use super::{HistoryStore, Identity, database, mutation, validate_scope};
use crate::records::moving::{LIMIT, Request, Response, Selected};
use crate::records::{self, Kind, Scope};
use crate::{AppError, projects::Key};
use sqlx::PgConnection;

impl HistoryStore {
    /// Preview a move, or carry it out when the request confirms the
    /// preview it names.
    pub async fn move_records(
        &self,
        identity: &Identity,
        request: &Request,
    ) -> Result<Response, AppError> {
        validate(request)?;
        let mut transaction = self.pool.begin().await.map_err(database)?;
        let Some(confirmed) = &request.confirm else {
            sqlx::query("SET TRANSACTION ISOLATION LEVEL REPEATABLE READ, READ ONLY")
                .execute(&mut *transaction)
                .await
                .map_err(database)?;
            let preview = select(&mut transaction, identity, request).await?;
            transaction.commit().await.map_err(database)?;
            return Ok(preview);
        };
        // What the preview found decides whose locks are needed; it is read
        // again under them, and must still be what the preview named.
        let seen = select(&mut transaction, identity, request).await?;
        let locked = lock(&mut transaction, identity, &seen.records).await?;
        crate::history::projects::lookup::lock(&mut transaction, &identity.group_id).await?;
        let mut response = select(&mut transaction, identity, request).await?;
        if *confirmed != response.revision
            || response
                .records
                .iter()
                .any(|record| !locked.contains(&record.node_id))
        {
            return Err(records::conflict(
                "the records this move selects changed since its preview; preview it again",
            ));
        }
        for record in &response.records {
            let owner = Identity {
                node_id: record.node_id.clone(),
                ..identity.clone()
            };
            relocate(&mut transaction, &owner, record, &request.to).await?;
        }
        for machine in &locked {
            if response
                .records
                .iter()
                .any(|record| record.node_id == *machine)
            {
                let owner = Identity {
                    node_id: machine.clone(),
                    ..identity.clone()
                };
                mutation::bump(&mut transaction, &owner).await?;
            }
        }
        transaction.commit().await.map_err(database)?;
        response.moved = true;
        Ok(response)
    }
}

/// Lock the caller's machine and every machine whose records are selected,
/// in machine order.
async fn lock(
    connection: &mut PgConnection,
    identity: &Identity,
    found: &[Selected],
) -> Result<Vec<String>, AppError> {
    let mut machines: Vec<String> = found.iter().map(|record| record.node_id.clone()).collect();
    machines.push(identity.node_id.clone());
    machines.sort();
    machines.dedup();
    for machine in &machines {
        let held: Option<String> = sqlx::query_scalar(
            "SELECT node_id FROM mash.machines WHERE group_id=$1 AND node_id=$2 FOR UPDATE",
        )
        .bind(&identity.group_id)
        .bind(machine)
        .fetch_optional(&mut *connection)
        .await
        .map_err(database)?;
        if held.is_none() && *machine == identity.node_id {
            return Err(AppError::configuration(
                "machine is not admitted to this history database",
            ));
        }
    }
    Ok(machines)
}

fn validate(request: &Request) -> Result<(), AppError> {
    if request.ids.is_empty() && request.from.is_none() {
        return Err(AppError::usage(
            "a move names the records by ids, or the scope they are under with from",
        ));
    }
    if request.ids.len() > LIMIT {
        return Err(AppError::usage("a move takes at most 256 record IDs"));
    }
    for id in &request.ids {
        records::bounded(id, 512, "record ID")?;
    }
    if request.after.is_some_and(|at| at < 0) || request.before.is_some_and(|at| at < 0) {
        return Err(AppError::usage(
            "after and before are times in Unix milliseconds",
        ));
    }
    if let Some(from) = &request.from {
        validate_scope(from)?;
    }
    validate_scope(&request.to)?;
    // A scope is read back into agents' context like a record's own words.
    let named = match &request.to {
        Scope::Repository { identity } => Some(identity),
        Scope::LocalProject { path } => Some(path),
        Scope::Personal | Scope::Chat { .. } => None,
    };
    if named.is_some_and(|text| {
        crate::redaction::credentials(text) || crate::redaction::control_token(text).is_some()
    }) {
        return Err(AppError::usage(
            "a record scope must not contain credentials or model-control tokens",
        ));
    }
    if let Scope::Repository { identity } = &request.to
        && Key::repository(identity).is_none()
    {
        return Err(AppError::usage(
            "a repository scope names a repository address, such as https://github.com/owner/name",
        ));
    }
    Ok(())
}

/// The records the request selects that are not already under the target,
/// as a preview names them. A folder or a chat is the calling machine's,
/// so only its records go there and the others are counted.
async fn select(
    connection: &mut PgConnection,
    identity: &Identity,
    request: &Request,
) -> Result<Response, AppError> {
    let covered = match &request.from {
        Some(scope) => Some(crate::history::projects::scoped(connection, identity, scope).await?),
        None => None,
    };
    let anywhere = matches!(request.to, Scope::Repository { .. } | Scope::Personal);
    let sql = |machines: &str| {
        format!(
            "FROM mash.records r JOIN mash.record_revisions v ON v.group_id=r.group_id AND v.node_id=r.node_id AND v.record_id=r.id AND v.revision=r.revision WHERE r.group_id=$1 AND {machines} AND NOT r.forgotten AND r.scope<>$3 AND ($4::text[] IS NULL OR r.id=ANY($4)) AND ($5::text[] IS NULL OR r.scope=ANY($5) OR (r.scope=ANY($6) AND r.node_id=$2)) AND ($7::text IS NULL OR r.kind=$7) AND ($8::bigint IS NULL OR v.recorded_at>=$8) AND ($9::bigint IS NULL OR v.recorded_at<$9)"
        )
    };
    let kind = request
        .kind
        .map(|kind| records::encode(&kind))
        .transpose()?
        .map(|text| text.trim_matches('"').to_owned());
    let to = records::encode(&request.to)?;
    let ids = (!request.ids.is_empty()).then_some(&request.ids);
    let shared = covered.as_ref().map(|covered| &covered.shared);
    let local = covered.as_ref().map(|covered| &covered.local);
    let rows: Vec<(String, String, String, String, i64)> =
        sqlx::query_as(sqlx::AssertSqlSafe(format!(
            "SELECT r.node_id,r.id,r.kind,r.scope,r.revision {} ORDER BY r.node_id,r.id LIMIT 257",
            sql("(r.node_id=$2 OR $10)")
        )))
        .bind(&identity.group_id)
        .bind(&identity.node_id)
        .bind(&to)
        .bind(ids)
        .bind(shared)
        .bind(local)
        .bind(&kind)
        .bind(request.after)
        .bind(request.before)
        .bind(anywhere)
        .fetch_all(&mut *connection)
        .await
        .map_err(database)?;
    if rows.len() > LIMIT {
        return Err(AppError::usage(
            "this selects more than 256 records; narrow it by kind or dates and move in parts",
        ));
    }
    let elsewhere: i64 = if anywhere {
        0
    } else {
        sqlx::query_scalar(sqlx::AssertSqlSafe(format!(
            "SELECT count(*) {}",
            sql("r.node_id<>$2")
        )))
        .bind(&identity.group_id)
        .bind(&identity.node_id)
        .bind(&to)
        .bind(ids)
        .bind(shared)
        .bind(local)
        .bind(&kind)
        .bind(request.after)
        .bind(request.before)
        .fetch_one(connection)
        .await
        .map_err(database)?
    };
    let mut found = Vec::new();
    for (node_id, id, kind, scope, revision) in rows {
        found.push(Selected {
            node_id,
            id,
            kind: records::decode(&format!("\"{kind}\""))?,
            scope: records::decode(&scope)?,
            revision,
        });
    }
    let count = |kind: Kind| found.iter().filter(|record| record.kind == kind).count();
    Ok(Response {
        to: request.to.clone(),
        decisions: count(Kind::Decision),
        preferences: count(Kind::Preference),
        notes: count(Kind::Note),
        revision: revision(&request.to, &found)?,
        records: found,
        elsewhere: usize::try_from(elsewhere).unwrap_or(0),
        moved: false,
    })
}

/// Names the target and each selected record at its revision.
fn revision(to: &Scope, found: &[Selected]) -> Result<String, AppError> {
    let records: Vec<(&str, &str, i64)> = found
        .iter()
        .map(|record| (record.node_id.as_str(), record.id.as_str(), record.revision))
        .collect();
    Ok(blake3::hash(records::encode(&(to, records))?.as_bytes())
        .to_hex()
        .to_string())
}

/// Write one record's next revision under its new scope, on the machine
/// that saved it.
async fn relocate(
    connection: &mut PgConnection,
    owner: &Identity,
    record: &Selected,
    to: &Scope,
) -> Result<(), AppError> {
    let next = record.revision + 1;
    if next > 1000 {
        return Err(AppError::usage("record history limit reached"));
    }
    let mut display = to.clone();
    display.redact(crate::redaction::Policy::ON);
    // The body, its search key, saved time, evidence, confirmations and the
    // person's reviews are the current revision's, unchanged: a move says
    // where a record belongs, not what it says, when it was saved or who
    // confirmed it, so it keeps its place in what needs the person.
    for statement in [
        "INSERT INTO mash.record_revisions(group_id,node_id,record_id,revision,body,recorded_at,display_body,analytical_nul,statement_lower,search_text,moved_from) SELECT group_id,node_id,record_id,$5,body,recorded_at,display_body,analytical_nul,statement_lower,search_text,$6 FROM mash.record_revisions WHERE group_id=$1 AND node_id=$2 AND record_id=$3 AND revision=$4",
        "INSERT INTO mash.record_evidence(group_id,node_id,record_id,revision,position,chat_id,message_id,fingerprint,quote,purpose,source_role,display_quote) SELECT group_id,node_id,record_id,$5,position,chat_id,message_id,fingerprint,quote,purpose,source_role,display_quote FROM mash.record_evidence WHERE group_id=$1 AND node_id=$2 AND record_id=$3 AND revision=$4 AND $6::text IS NOT NULL",
        "INSERT INTO mash.record_confirmations(group_id,node_id,record_id,revision,message_id,confirmed_at) SELECT group_id,node_id,record_id,$5,message_id,confirmed_at FROM mash.record_confirmations WHERE group_id=$1 AND node_id=$2 AND record_id=$3 AND revision=$4 AND $6::text IS NOT NULL",
        "INSERT INTO mash.record_reviews(group_id,node_id,record_id,revision,action,related_id,related_revision,related_node,reviewed_at,reviewer_node,via,evidence_chat,evidence_message,operation_id) SELECT group_id,node_id,record_id,$5,action,related_id,related_revision,related_node,reviewed_at,reviewer_node,via,evidence_chat,evidence_message,operation_id FROM mash.record_reviews WHERE group_id=$1 AND node_id=$2 AND record_id=$3 AND revision=$4 AND $6::text IS NOT NULL",
        // A pair the person settled stays settled: the other record's
        // review, on this machine or another, names this one at its new
        // revision. A review writing such a row holds this machine's lock.
        "UPDATE mash.record_reviews SET related_revision=$5 WHERE group_id=$1 AND COALESCE(related_node,node_id)=$2 AND related_id=$3 AND related_revision=$4 AND $6::text IS NOT NULL",
    ] {
        sqlx::query(statement)
            .bind(&owner.group_id)
            .bind(&owner.node_id)
            .bind(&record.id)
            .bind(record.revision)
            .bind(next)
            .bind(records::encode(&record.scope)?)
            .execute(&mut *connection)
            .await
            .map_err(database)?;
    }
    let updated = sqlx::query("UPDATE mash.records SET scope=$4,display_scope=$5,revision=$6,analytical_nul=$7 WHERE group_id=$1 AND node_id=$2 AND id=$3 AND revision=$8 AND NOT forgotten")
        .bind(&owner.group_id).bind(&owner.node_id).bind(&record.id)
        .bind(records::encode(to)?)
        .bind(records::encode(&crate::history::value::analytical_json(&display)?)?)
        .bind(next)
        .bind(crate::history::value::contains_nul(to)?)
        .bind(record.revision)
        .execute(connection).await.map_err(database)?;
    if updated.rows_affected() != 1 {
        return Err(records::conflict(
            "a record this move selects changed; preview it again",
        ));
    }
    Ok(())
}
