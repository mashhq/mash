use super::{AppError, Identity, PgConnection, database, records};
use sqlx::types::Json;

#[derive(sqlx::FromRow)]
struct EvidenceRow {
    chat_id: String,
    message_id: String,
    fingerprint: String,
    #[sqlx(try_from = "crate::history::value::Utf8")]
    quote: String,
    purpose: Option<Json<records::EvidenceUse>>,
    source_role: Option<String>,
    current: bool,
}

pub(super) async fn read(
    connection: &mut PgConnection,
    identity: &Identity,
    id: &str,
    revision: i64,
    body: records::Body,
    recorded_at: i64,
) -> Result<records::RecordRevision, AppError> {
    let rows = sqlx::query_as::<_, EvidenceRow>("SELECT e.chat_id,e.message_id,e.fingerprint,e.quote,to_jsonb(e.purpose) AS purpose,e.source_role,coalesce((m.content_fingerprint=e.fingerprint AND position(e.quote IN m.content)>0 AND (e.source_role IS NULL OR e.source_role=m.role)),false) OR (m.id IS NULL AND NOT EXISTS(SELECT 1 FROM mash.tombstones t WHERE t.group_id=e.group_id AND t.node_id=e.node_id AND t.chat_id=e.chat_id) AND NOT EXISTS(SELECT 1 FROM mash.chats c WHERE c.group_id=e.group_id AND c.node_id=e.node_id AND c.id=e.chat_id AND coalesce(c.updated_at,c.created_at,9223372036854775807)>=$5)) AS current FROM mash.record_evidence e LEFT JOIN mash.message_details m ON m.group_id=e.group_id AND m.node_id=e.node_id AND m.chat_id=e.chat_id AND m.id=e.message_id WHERE e.group_id=$1 AND e.node_id=$2 AND e.record_id=$3 AND e.revision=$4 ORDER BY e.position")
        .bind(&identity.group_id).bind(&identity.node_id).bind(id).bind(revision).bind(recorded_at)
        .fetch_all(&mut *connection).await.map_err(database)?;
    let evidence_current = !rows.is_empty() && rows.iter().all(|row| row.current);
    let evidence = rows
        .into_iter()
        .map(|row| records::Evidence {
            chat_id: row.chat_id,
            message_id: row.message_id,
            fingerprint: row.fingerprint,
            quote: row.quote,
            purpose: row.purpose.map(|value| value.0),
            source_role: row.source_role.map(crate::role::Role::from),
        })
        .collect();
    let confirmations: Vec<(String,i64)> = sqlx::query_as("SELECT message_id,confirmed_at FROM mash.record_confirmations WHERE group_id=$1 AND node_id=$2 AND record_id=$3 AND revision=$4 ORDER BY confirmed_at,message_id")
        .bind(&identity.group_id).bind(&identity.node_id).bind(id).bind(revision).fetch_all(&mut *connection).await.map_err(database)?;
    // A revision a move wrote keeps the scope the record had before it.
    let moved_from: Option<String> = sqlx::query_scalar("SELECT moved_from FROM mash.record_revisions WHERE group_id=$1 AND node_id=$2 AND record_id=$3 AND revision=$4")
        .bind(&identity.group_id).bind(&identity.node_id).bind(id).bind(revision).fetch_optional(&mut *connection).await.map_err(database)?.flatten();
    Ok(records::RecordRevision {
        revision,
        body,
        recorded_at,
        evidence,
        evidence_current,
        confirmations: u32::try_from(confirmations.len())
            .map_err(|_| AppError::database_data("confirmation count out of range"))?,
        confirmation_history: confirmations
            .into_iter()
            .map(|(message_id, confirmed_at)| records::Confirmation {
                message_id,
                confirmed_at,
            })
            .collect(),
        moved_from: moved_from.as_deref().map(records::decode).transpose()?,
    })
}
