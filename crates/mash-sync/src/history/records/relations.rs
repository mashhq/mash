use super::changes::{first, receipt};
use super::{AppError, Identity, PgConnection, database, evidence, mutation, records};

pub(super) async fn link(
    connection: &mut PgConnection,
    identity: &Identity,
    expected: &records::Expected,
    target: &records::Expected,
    relation: records::AssertionRelation,
    timestamp: i64,
) -> Result<records::Receipt, AppError> {
    let left = mutation::current(connection, identity, expected).await?;
    let right = mutation::current(connection, identity, target).await?;
    if expected.id == target.id || left.scope != right.scope {
        return Err(AppError::usage(
            "record links require distinct records in the same owner and scope",
        ));
    }
    for record in [&left, &right] {
        let revision = first(record)?;
        if revision.body.review != records::Review::Established
            || !revision.body.applies_at(timestamp)
            || !revision.evidence_current
        {
            return Err(AppError::usage(
                "record links require established current records with current evidence",
            ));
        }
    }
    let relation = match relation {
        records::AssertionRelation::Supports => "supports",
        records::AssertionRelation::Contradicts => "contradicts",
    };
    let opposite: bool = sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM mash.record_links WHERE group_id=$1 AND node_id=$2 AND ((source_id=$3 AND target_id=$4) OR (source_id=$4 AND target_id=$3)) AND relation IN ('supports','contradicts') AND relation<>$5)")
        .bind(&identity.group_id).bind(&identity.node_id).bind(&expected.id).bind(&target.id).bind(relation).fetch_one(&mut *connection).await.map_err(database)?;
    if opposite {
        return Err(records::conflict(
            "opposite relationship already recorded; retire or supersede the changed claim",
        ));
    }
    let inserted = sqlx::query("INSERT INTO mash.record_links(group_id,node_id,source_id,target_id,relation,linked_at) VALUES($1,$2,$3,$4,$5,$6) ON CONFLICT DO NOTHING")
        .bind(&identity.group_id).bind(&identity.node_id).bind(&expected.id).bind(&target.id).bind(relation).bind(timestamp).execute(connection).await.map_err(database)?.rows_affected();
    Ok(records::Receipt {
        related: Some(target.clone()),
        reused: inserted == 0,
        ..receipt(expected.id.clone(), expected.revision)
    })
}

pub(super) async fn confirm(
    connection: &mut PgConnection,
    identity: &Identity,
    expected: &records::Expected,
    citations: &[records::Citation],
    timestamp: i64,
) -> Result<records::Receipt, AppError> {
    let record = mutation::current(connection, identity, expected).await?;
    let revision = first(&record)?;
    let body = &revision.body;
    if body.review != records::Review::Established || !body.details.current() {
        return Err(AppError::usage(
            "only established current records can be confirmed; use revise to establish a candidate",
        ));
    }
    let endorsement = evidence::requires_endorsement(body);
    let sources =
        evidence::verify(connection, identity, &record.scope, citations, endorsement).await?;
    let mut position = revision.evidence.len();
    if position + sources.len() > 256 {
        return Err(AppError::usage("confirmation evidence limit reached"));
    }
    for source in sources {
        if endorsement
            && (source.purpose != Some(records::EvidenceUse::Endorsement)
                || source.source_role != Some(crate::role::Role::User))
        {
            continue;
        }
        if revision
            .evidence
            .iter()
            .any(|existing| existing.message_id == source.message_id)
        {
            continue;
        }
        let inserted = sqlx::query("INSERT INTO mash.record_confirmations(group_id,node_id,record_id,revision,message_id,confirmed_at) VALUES($1,$2,$3,$4,$5,$6) ON CONFLICT DO NOTHING")
            .bind(&identity.group_id).bind(&identity.node_id).bind(&expected.id).bind(expected.revision).bind(&source.message_id).bind(timestamp)
            .execute(&mut *connection).await.map_err(database)?.rows_affected();
        if inserted > 0 {
            mutation::insert_evidence(
                connection,
                identity,
                &expected.id,
                expected.revision,
                position,
                &source,
            )
            .await?;
            position += 1;
        }
    }
    Ok(receipt(expected.id.clone(), expected.revision))
}
