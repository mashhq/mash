//! When a record's statement held, and which agent's chat first supports it,
//! derived from the revision chain and its evidence rather than stored.
use super::{AppError, Identity, PgConnection, database, records};
use crate::provider::Provider;
use sqlx::types::Json;

/// When the current revision of `id` began to hold and, for a superseded or
/// withdrawn record, when it stopped (Unix ms).
pub(super) async fn span(
    connection: &mut PgConnection,
    identity: &Identity,
    id: &str,
    revision: i64,
    body: &records::Body,
) -> Result<(Option<i64>, Option<i64>), AppError> {
    let from = match body.effective_at {
        Some(at) => Some(at),
        None => sqlx::query_scalar("SELECT min(m.created_at) FROM mash.record_evidence e JOIN mash.messages m ON m.group_id=e.group_id AND m.node_id=e.node_id AND m.chat_id=e.chat_id AND m.id=e.message_id WHERE e.group_id=$1 AND e.node_id=$2 AND e.record_id=$3 AND e.revision=$4")
            .bind(&identity.group_id).bind(&identity.node_id).bind(id).bind(revision)
            .fetch_one(&mut *connection).await.map_err(database)?,
    };
    let until = if ended(&body.details) {
        until(connection, identity, id, revision).await?
    } else {
        None
    };
    Ok((from, until))
}

/// Fill in when `record`'s current statement held and whose chat first
/// supports it.
pub(super) async fn stamp(
    connection: &mut PgConnection,
    identity: &Identity,
    record: &mut records::Record,
) -> Result<(), AppError> {
    let current = record.current_revision;
    let shown = record
        .revisions
        .iter()
        .find(|item| item.revision == current);
    // An older page of history leaves the current revision out.
    let body = match shown {
        Some(revision) => revision.body.clone(),
        None => sqlx::query_scalar::<_, Json<records::Body>>("SELECT body FROM mash.record_revisions WHERE group_id=$1 AND node_id=$2 AND record_id=$3 AND revision=$4")
            .bind(&identity.group_id).bind(&identity.node_id).bind(&record.id).bind(current)
            .fetch_one(&mut *connection).await.map_err(database)?.0,
    };
    (record.valid_from, record.valid_until) =
        span(connection, identity, &record.id, current, &body).await?;
    record.agent = agent(connection, identity, &record.id).await?;
    Ok(())
}

/// Whether a record with this span held at `at`: from its start, up to but
/// not including its end. An unknown start never holds.
pub(super) fn held(from: Option<i64>, until: Option<i64>, at: i64) -> bool {
    from.is_some_and(|from| from <= at) && until.is_none_or(|until| at < until)
}

/// The record stopped holding, rather than never starting to.
pub(super) const fn ended(details: &records::Details) -> bool {
    use records::{DecisionState, NoteState, PreferenceState};
    matches!(
        details,
        records::Details::Decision {
            state: DecisionState::Superseded | DecisionState::Withdrawn,
            ..
        } | records::Details::Preference {
            state: PreferenceState::Superseded | PreferenceState::Withdrawn,
            ..
        } | records::Details::Note {
            state: NoteState::Superseded | NoteState::Withdrawn
        }
    )
}

/// The successor's effective time, else when the successor was first saved;
/// without a live successor, the first revision after the record last held.
/// A record the person's review withdrew held until that review.
async fn until(
    connection: &mut PgConnection,
    identity: &Identity,
    id: &str,
    revision: i64,
) -> Result<Option<i64>, AppError> {
    // The person's review withdrew this revision: it held until then.
    let reviewed: Option<i64> = sqlx::query_scalar("SELECT min(reviewed_at) FROM mash.record_reviews WHERE group_id=$1 AND node_id=$2 AND record_id=$3 AND revision=$4 AND action='withdraw'")
        .bind(&identity.group_id).bind(&identity.node_id).bind(id).bind(revision)
        .fetch_one(&mut *connection).await.map_err(database)?;
    if reviewed.is_some() {
        return Ok(reviewed);
    }
    let successor: Option<i64> = sqlx::query_scalar("SELECT coalesce((sv.display_body->>'effective_at')::bigint,(SELECT f.recorded_at FROM mash.record_revisions f WHERE f.group_id=s.group_id AND f.node_id=s.node_id AND f.record_id=s.id AND f.revision=1)) FROM mash.record_links l JOIN mash.records s ON s.group_id=l.group_id AND s.node_id=l.node_id AND s.id=l.source_id JOIN mash.record_revisions sv ON sv.group_id=s.group_id AND sv.node_id=s.node_id AND sv.record_id=s.id AND sv.revision=s.revision WHERE l.group_id=$1 AND l.node_id=$2 AND l.target_id=$3 AND l.relation='supersedes' AND NOT s.forgotten ORDER BY l.source_id LIMIT 1")
        .bind(&identity.group_id).bind(&identity.node_id).bind(id)
        .fetch_optional(&mut *connection).await.map_err(database)?.flatten();
    if successor.is_some() {
        return Ok(successor);
    }
    sqlx::query_scalar("SELECT min(v.recorded_at) FROM mash.record_revisions v WHERE v.group_id=$1 AND v.node_id=$2 AND v.record_id=$3 AND v.revision>coalesce((SELECT max(h.revision) FROM mash.record_revisions h WHERE h.group_id=v.group_id AND h.node_id=v.node_id AND h.record_id=v.record_id AND h.display_body->'details'->>'state' IN ('accepted','active')),0)")
        .bind(&identity.group_id).bind(&identity.node_id).bind(id)
        .fetch_one(connection).await.map_err(database)
}

/// The agent of the chat holding the first revision's first endorsement,
/// else its first evidence.
pub(super) async fn agent(
    connection: &mut PgConnection,
    identity: &Identity,
    id: &str,
) -> Result<Option<Provider>, AppError> {
    let agent: Option<Json<Provider>> = sqlx::query_scalar("SELECT to_jsonb(c.provider) FROM mash.record_evidence e JOIN mash.chats c ON c.group_id=e.group_id AND c.node_id=e.node_id AND c.id=e.chat_id WHERE e.group_id=$1 AND e.node_id=$2 AND e.record_id=$3 AND e.revision=1 ORDER BY coalesce(e.purpose='endorsement',false) DESC,e.position LIMIT 1")
        .bind(&identity.group_id).bind(&identity.node_id).bind(id)
        .fetch_optional(connection).await.map_err(database)?;
    Ok(agent.map(|agent| agent.0))
}
