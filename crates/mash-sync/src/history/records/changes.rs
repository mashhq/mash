use super::{AppError, Identity, PgConnection, database, evidence, mutation, records};

#[expect(
    clippy::too_many_lines,
    reason = "exhaustive typed mutation dispatch keeps each state transition explicit"
)]
pub(super) async fn apply(
    connection: &mut PgConnection,
    identity: &Identity,
    request: &records::Mutation,
    timestamp: i64,
) -> Result<records::Receipt, AppError> {
    let id = format!(
        "record/{}/{}",
        mutation::owner(connection, identity).await?,
        blake3::hash(request.operation_id.as_bytes()).to_hex()
    );
    match &request.change {
        records::Change::Create {
            scope,
            body,
            evidence: citations,
            on_duplicate,
        } => {
            let sources = verified(connection, identity, scope, body, citations).await?;
            if let Some(receipt) = duplicate(connection, identity, scope, body).await? {
                if matches!(on_duplicate, records::DuplicatePolicy::Report) {
                    return Err(records::conflict(&format!(
                        "exact live record already exists: {} at revision {}; inspect it or explicitly set on_duplicate=reuse",
                        receipt.record_id, receipt.revision
                    )));
                }
                return Ok(receipt);
            }
            create(connection, identity, &id, scope, body, &sources, timestamp).await?;
            Ok(receipt(id, 1))
        }
        records::Change::Revise {
            scope,
            expected,
            body,
            evidence: citations,
        } => {
            let record = mutation::current(connection, identity, expected).await?;
            same_scope(&record, scope.as_ref())?;
            let previous = first(&record)?.body.clone();
            if previous.details.kind() != body.details.kind() {
                return Err(AppError::usage("revision cannot change record kind"));
            }
            if previous.details.superseded() || body.details.superseded() {
                return Err(records::conflict(
                    "superseded records cannot be revived or edited; create a new choice",
                ));
            }
            evidence::keeps_author(&previous, body)?;
            let sources = verified(connection, identity, &record.scope, body, citations).await?;
            mutation::insert_revision(
                connection,
                identity,
                &expected.id,
                expected.revision + 1,
                body,
                &sources,
                timestamp,
            )
            .await?;
            Ok(receipt(expected.id.clone(), expected.revision + 1))
        }
        records::Change::Supersede {
            scope,
            expected,
            body,
            evidence: citations,
        } => {
            let record = mutation::current(connection, identity, expected).await?;
            same_scope(&record, scope.as_ref())?;
            let previous = first(&record)?;
            if body
                .effective_at
                .zip(previous.body.effective_at)
                .is_some_and(|(new, old)| new < old)
            {
                return Err(AppError::usage(
                    "an older choice cannot supersede a later decision",
                ));
            }
            if previous.body.details.kind() != body.details.kind()
                || !body.details.current()
                || body.review != records::Review::Established
            {
                return Err(AppError::usage(
                    "successor must be an established current record of the same kind",
                ));
            }
            evidence::keeps_author(&previous.body, body)?;
            let mut retired = previous.body.clone();
            retired.details.supersede()?;
            let sources = verified(connection, identity, &record.scope, body, citations).await?;
            create(
                connection,
                identity,
                &id,
                &record.scope,
                body,
                &sources,
                timestamp,
            )
            .await?;
            mutation::insert_revision(
                connection,
                identity,
                &expected.id,
                expected.revision + 1,
                &retired,
                &previous.evidence,
                timestamp,
            )
            .await?;
            sqlx::query("INSERT INTO mash.record_links(group_id,node_id,source_id,target_id,relation,linked_at) VALUES($1,$2,$3,$4,'supersedes',$5)")
                .bind(&identity.group_id).bind(&identity.node_id).bind(&id).bind(&expected.id).bind(timestamp).execute(connection).await.map_err(database)?;
            Ok(records::Receipt {
                related: Some(records::Expected {
                    id: expected.id.clone(),
                    revision: expected.revision + 1,
                }),
                ..receipt(id, 1)
            })
        }
        records::Change::Confirm {
            expected,
            evidence: citations,
        } => super::relations::confirm(connection, identity, expected, citations, timestamp).await,
        records::Change::Link {
            expected,
            target,
            relation,
        } => {
            super::relations::link(connection, identity, expected, target, *relation, timestamp)
                .await
        }
        records::Change::Forget { expected } => {
            mutation::current(connection, identity, expected).await?;
            // `mutate_record` took the locks of every machine whose review
            // names the record (`HistoryStore::forgetting`).
            let locked =
                mutation::naming(connection, identity, std::slice::from_ref(&expected.id)).await?;
            if !mutation::purge(connection, identity, &expected.id, &locked).await? {
                return Err(AppError::internal("a record's forget lost its locks"));
            }
            Ok(receipt(expected.id.clone(), expected.revision + 1))
        }
        // A review is written under the lock of the record's own machine,
        // which `mutate_record` hands to `review_record` before this.
        records::Change::Review { .. } => Err(AppError::internal(
            "a record review reached the owner's changes",
        )),
    }
}

pub(super) fn first(record: &records::Record) -> Result<&records::RecordRevision, AppError> {
    record
        .revisions
        .first()
        .ok_or_else(|| AppError::database_data("missing record revision"))
}

/// A revise or supersede may repeat the record's scope, as a create gives
/// one; it never changes it. A record moves to another project only through
/// a project decision.
fn same_scope(record: &records::Record, given: Option<&records::Scope>) -> Result<(), AppError> {
    match given {
        Some(scope) if *scope != record.scope => Err(AppError::usage(records::SCOPE_UNCHANGED)),
        _ => Ok(()),
    }
}

pub(super) fn receipt(id: String, revision: i64) -> records::Receipt {
    records::Receipt {
        record_id: id,
        revision,
        related: None,
        related_node: None,
        reused: false,
        may_conflict: Vec::new(),
    }
}

async fn verified(
    connection: &mut PgConnection,
    identity: &Identity,
    scope: &records::Scope,
    body: &records::Body,
    citations: &[records::Citation],
) -> Result<Vec<records::Evidence>, AppError> {
    super::validate_scope(scope)?;
    body.validate()?;
    body.check_text()?;
    let sources = evidence::verify(
        connection,
        identity,
        scope,
        citations,
        evidence::requires_endorsement(body),
    )
    .await?;
    evidence::agent_authored(body, &sources)?;
    Ok(sources)
}

async fn create(
    connection: &mut PgConnection,
    identity: &Identity,
    id: &str,
    scope: &records::Scope,
    body: &records::Body,
    sources: &[records::Evidence],
    timestamp: i64,
) -> Result<(), AppError> {
    if body.details.superseded() {
        return Err(AppError::usage(
            "create a successor through supersede, not an already superseded record",
        ));
    }
    let owner = mutation::owner(connection, identity).await?;
    let mut display = scope.clone();
    match &mut display {
        records::Scope::Repository { identity } => {
            *identity = crate::redaction::Policy::ON.text(identity);
        }
        records::Scope::LocalProject { path } => *path = crate::redaction::Policy::ON.text(path),
        records::Scope::Personal | records::Scope::Chat { .. } => {}
    }
    sqlx::query("INSERT INTO mash.records(group_id,node_id,id,owner,kind,scope,display_scope,revision,analytical_nul) VALUES($1,$2,$3,$4,$5,$6,$7,1,$8)")
        .bind(&identity.group_id).bind(&identity.node_id).bind(id).bind(owner).bind(body.details.kind())
        .bind(records::encode(scope)?).bind(records::encode(&crate::history::value::analytical_json(&display)?)?)
        .bind(crate::history::value::contains_nul(scope)?).execute(&mut *connection).await.map_err(database)?;
    mutation::insert_revision(connection, identity, id, 1, body, sources, timestamp).await
}

pub(super) fn exact(left: &records::Body, right: &records::Body) -> bool {
    left.statement == right.statement
        && left.rationale == right.rationale
        && left.review == right.review
        && left.details == right.details
        && left.effective_at == right.effective_at
}

async fn duplicate(
    connection: &mut PgConnection,
    identity: &Identity,
    scope: &records::Scope,
    body: &records::Body,
) -> Result<Option<records::Receipt>, AppError> {
    let ids: Vec<String> = sqlx::query_scalar("SELECT r.id FROM mash.records r JOIN mash.record_revisions v ON v.group_id=r.group_id AND v.node_id=r.node_id AND v.record_id=r.id AND v.revision=r.revision WHERE r.group_id=$1 AND r.node_id=$2 AND NOT r.forgotten AND r.scope=$3 AND r.kind=$4 AND v.statement_lower=(SELECT string_agg(convert_to(lower(part),'UTF8'),decode('00','hex') ORDER BY ordinal) FROM unnest($5::text[]) WITH ORDINALITY AS parts(part,ordinal)) ORDER BY r.id")
        .bind(&identity.group_id).bind(&identity.node_id).bind(records::encode(scope)?).bind(body.details.kind()).bind(body.statement.split('\0').collect::<Vec<_>>())
        .fetch_all(&mut *connection).await.map_err(database)?;
    for id in ids {
        let record = super::reading::read(
            connection,
            identity,
            &records::Get {
                id,
                ..Default::default()
            },
        )
        .await?;
        let revision = first(&record)?;
        let active = revision.body.details.current()
            || matches!(
                revision.body.details,
                records::Details::Decision {
                    state: records::DecisionState::Proposed,
                    ..
                }
            );
        if active && revision.evidence_current && exact(&revision.body, body) {
            return Ok(Some(records::Receipt {
                reused: true,
                ..receipt(record.id, record.current_revision)
            }));
        }
    }
    Ok(None)
}
