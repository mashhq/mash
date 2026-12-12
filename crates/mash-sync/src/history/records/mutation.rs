use super::{AppError, HistoryStore, Identity, PgConnection, database, records};
use crate::history::value::{JsonText, analytical, analytical_json, contains_nul};
use sqlx::types::Json;

impl HistoryStore {
    pub async fn mutate_record(
        &self,
        identity: &Identity,
        request: &records::Mutation,
    ) -> Result<records::Receipt, AppError> {
        records::bounded(&request.operation_id, 256, "operation ID")?;
        let serialized = records::encode(request)?;
        if serialized.len() > 160_000 {
            return Err(AppError::usage("record operation exceeds 160000 bytes"));
        }
        let digest = blake3::hash(serialized.as_bytes()).to_hex().to_string();
        if let Some(review) = super::review::of(request) {
            return self.review_record(identity, &review).await;
        }
        let mut transaction = self.write(identity).await?;
        let previous: Option<(String,Json<records::Receipt>)> = sqlx::query_as("SELECT request_digest,result FROM mash.record_operations WHERE group_id=$1 AND node_id=$2 AND operation_id=$3")
            .bind(&identity.group_id).bind(&identity.node_id).bind(&request.operation_id).fetch_optional(&mut *transaction).await.map_err(database)?;
        // A saved statement is answered with what it may conflict with.
        let saved = matches!(
            request.change,
            records::Change::Create { .. }
                | records::Change::Revise { .. }
                | records::Change::Supersede { .. }
        );
        if let Some((stored, mut result)) = previous {
            if stored != digest {
                return Err(records::conflict(
                    "operation ID was already used for a different request",
                ));
            }
            if saved {
                super::suggestions::attach(&mut transaction, identity, [&mut result.0]).await?;
            }
            return Ok(result.0);
        }
        let mut result =
            super::changes::apply(&mut transaction, identity, request, super::now()?).await?;
        sqlx::query("INSERT INTO mash.record_operations(group_id,node_id,operation_id,request_digest,result) VALUES($1,$2,$3,$4,$5)")
            .bind(&identity.group_id).bind(&identity.node_id).bind(&request.operation_id).bind(digest).bind(Json(&result))
            .execute(&mut *transaction).await.map_err(database)?;
        bump(&mut transaction, identity).await?;
        if saved {
            super::suggestions::attach(&mut transaction, identity, [&mut result]).await?;
        }
        transaction.commit().await.map_err(database)?;
        Ok(result)
    }
}

pub(in crate::history) async fn bump(
    connection: &mut PgConnection,
    identity: &Identity,
) -> Result<(), AppError> {
    sqlx::query("UPDATE mash.machines SET record_revision=record_revision+1 WHERE group_id=$1 AND node_id=$2")
        .bind(&identity.group_id).bind(&identity.node_id).execute(connection).await.map_err(database)?;
    Ok(())
}

pub(super) async fn owner(
    connection: &mut PgConnection,
    identity: &Identity,
) -> Result<String, AppError> {
    sqlx::query_scalar("SELECT record_owner FROM mash.machines WHERE group_id=$1 AND node_id=$2")
        .bind(&identity.group_id)
        .bind(&identity.node_id)
        .fetch_one(connection)
        .await
        .map_err(database)
}

pub(super) async fn current(
    connection: &mut PgConnection,
    identity: &Identity,
    expected: &records::Expected,
) -> Result<records::Record, AppError> {
    let record = super::reading::stored(
        connection,
        identity,
        &records::Get {
            id: expected.id.clone(),
            ..Default::default()
        },
    )
    .await?;
    if record.owner != owner(connection, identity).await? {
        return Err(AppError::usage("only the record owner may edit it"));
    }
    if record.current_revision != expected.revision {
        return Err(records::conflict(
            "record revision changed; reread before editing",
        ));
    }
    Ok(record)
}

pub(super) async fn insert_revision(
    connection: &mut PgConnection,
    identity: &Identity,
    id: &str,
    revision: i64,
    body: &records::Body,
    sources: &[records::Evidence],
    timestamp: i64,
) -> Result<(), AppError> {
    if revision > 1000 {
        return Err(AppError::usage("record history limit reached"));
    }
    insert_body(connection, identity, id, revision, body, timestamp).await?;
    for (position, source) in sources.iter().enumerate() {
        insert_evidence(connection, identity, id, revision, position, source).await?;
    }
    sqlx::query("UPDATE mash.records SET revision=$4 WHERE group_id=$1 AND node_id=$2 AND id=$3")
        .bind(&identity.group_id)
        .bind(&identity.node_id)
        .bind(id)
        .bind(revision)
        .execute(connection)
        .await
        .map_err(database)?;
    Ok(())
}

pub(in crate::history) async fn insert_body(
    connection: &mut PgConnection,
    identity: &Identity,
    id: &str,
    revision: i64,
    body: &records::Body,
    timestamp: i64,
) -> Result<(), AppError> {
    let mut display = body.clone();
    display.redact(crate::redaction::Policy::ON);
    // Use the database's case mapping for consistency with migrated rows.
    // NUL-separated text parameters rejoin losslessly as UTF-8 bytes.
    sqlx::query("INSERT INTO mash.record_revisions(group_id,node_id,record_id,revision,body,display_body,recorded_at,statement_lower,analytical_nul) VALUES($1,$2,$3,$4,$5,$6,$7,(SELECT string_agg(convert_to(lower(part),'UTF8'),decode('00','hex') ORDER BY ordinal) FROM unnest($8::text[]) WITH ORDINALITY AS parts(part,ordinal)),$9)")
        .bind(&identity.group_id).bind(&identity.node_id).bind(id).bind(revision)
        .bind(JsonText(body)).bind(Json(analytical_json(&display)?)).bind(timestamp)
        .bind(body.statement.split('\0').collect::<Vec<_>>()).bind(contains_nul(body)?)
        .execute(&mut *connection).await.map_err(database)?;
    super::search_text::refresh(connection, identity, id, revision).await
}

pub(in crate::history) async fn insert_evidence(
    connection: &mut PgConnection,
    identity: &Identity,
    id: &str,
    revision: i64,
    position: usize,
    source: &records::Evidence,
) -> Result<(), AppError> {
    let purpose = source.purpose.map(|purpose| match purpose {
        records::EvidenceUse::Context => "context",
        records::EvidenceUse::Endorsement => "endorsement",
        records::EvidenceUse::Report => "report",
    });
    sqlx::query("INSERT INTO mash.record_evidence(group_id,node_id,record_id,revision,position,chat_id,message_id,fingerprint,quote,display_quote,purpose,source_role) VALUES($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11,$12)")
        .bind(&identity.group_id).bind(&identity.node_id).bind(id).bind(revision).bind(i32::try_from(position).map_err(|_|AppError::usage("too much record evidence"))?)
        .bind(&source.chat_id).bind(&source.message_id).bind(&source.fingerprint).bind(source.quote.as_bytes()).bind(analytical(&crate::redaction::Policy::ON.text(&source.quote)))
        .bind(purpose).bind(source.source_role.as_ref().map(crate::role::Role::as_str)).execute(&mut *connection).await.map_err(database)?;
    if source.quote.contains('\0') {
        sqlx::query("UPDATE mash.record_revisions SET analytical_nul=true WHERE group_id=$1 AND node_id=$2 AND record_id=$3 AND revision=$4")
            .bind(&identity.group_id).bind(&identity.node_id).bind(id).bind(revision)
            .execute(&mut *connection).await.map_err(database)?;
    }
    // The quote is part of the revision's full-text key.
    super::search_text::refresh(connection, identity, id, revision).await
}

pub(in crate::history) async fn purge(
    connection: &mut PgConnection,
    identity: &Identity,
    id: &str,
) -> Result<(), AppError> {
    sqlx::query(
        "DELETE FROM mash.record_revisions WHERE group_id=$1 AND node_id=$2 AND record_id=$3",
    )
    .bind(&identity.group_id)
    .bind(&identity.node_id)
    .bind(id)
    .execute(&mut *connection)
    .await
    .map_err(database)?;
    // Its own reviews went with its revisions; these name it as the other
    // record of a pair, on its machine or another. A review that writes such
    // a row holds this machine's lock too, so none is being written now.
    let others: Vec<String> = sqlx::query_scalar(
        "DELETE FROM mash.record_reviews WHERE group_id=$1 AND COALESCE(related_node,node_id)=$2 AND related_id=$3 AND node_id<>$2 RETURNING node_id",
    )
    .bind(&identity.group_id)
    .bind(&identity.node_id)
    .bind(id)
    .fetch_all(&mut *connection)
    .await
    .map_err(database)?;
    sqlx::query(
        "DELETE FROM mash.record_reviews WHERE group_id=$1 AND node_id=$2 AND related_id=$3 AND related_node IS NULL",
    )
    .bind(&identity.group_id)
    .bind(&identity.node_id)
    .bind(id)
    .execute(&mut *connection)
    .await
    .map_err(database)?;
    // Another machine's record now reads without the review naming this
    // one; its record revision says so, as a review's own write does. That
    // takes its machine lock after this one's, out of machine order: a
    // review of the same pair waiting in between is a deadlock PostgreSQL
    // breaks: the aborted side answers a retryable error, and its operation
    // ID makes sending it again safe.
    if !others.is_empty() {
        sqlx::query("UPDATE mash.machines SET record_revision=record_revision+1 WHERE group_id=$1 AND node_id=ANY($2)")
            .bind(&identity.group_id).bind(&others)
            .execute(&mut *connection).await.map_err(database)?;
    }
    sqlx::query("DELETE FROM mash.record_links WHERE group_id=$1 AND node_id=$2 AND (source_id=$3 OR target_id=$3)")
        .bind(&identity.group_id).bind(&identity.node_id).bind(id).execute(&mut *connection).await.map_err(database)?;
    sqlx::query("UPDATE mash.records SET forgotten=true,revision=revision+1,scope='null',display_scope='null' WHERE group_id=$1 AND node_id=$2 AND id=$3")
        .bind(&identity.group_id).bind(&identity.node_id).bind(id).execute(&mut *connection).await.map_err(database)?;
    crate::history::usage::forget_record(connection, &identity.group_id, &identity.node_id, id)
        .await?;
    // A rename only this record showed goes with it.
    crate::history::projects::prune(connection, &identity.group_id).await
}
