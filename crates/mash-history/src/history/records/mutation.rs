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
        let mut transaction = match &request.change {
            records::Change::Forget { expected } => self.forgetting(identity, &expected.id).await?,
            _ => self.write_records(identity).await?,
        };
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
        if matches!(request.change, records::Change::Forget { .. }) {
            // Statement statistics can name what was forgotten.
            self.reset_statements().await?;
        }
        Ok(result)
    }
}

impl HistoryStore {
    /// The transaction a record's forget runs in: it holds this machine's
    /// record lock and those of the machines holding reviews that name the
    /// record, taken in machine order (`locks::lock_records`) like a chat's
    /// forget and a review of a pair. The machines are read before any lock
    /// is held; a review naming the record written in between holds this
    /// machine's record lock, so once it is held the set is read again and
    /// the forget starts over if it grew.
    async fn forgetting(
        &self,
        identity: &Identity,
        id: &str,
    ) -> Result<sqlx::Transaction<'_, sqlx::Postgres>, AppError> {
        let ids = [id.to_owned()];
        for _ in 0..crate::history::forget::LOCK_ROUNDS {
            let mut transaction = self.pool.begin().await.map_err(database)?;
            let machines = naming(&mut transaction, identity, &ids).await?;
            let locked =
                crate::history::locks::lock_records(&mut transaction, identity, machines).await?;
            let now = naming(&mut transaction, identity, &ids).await?;
            if now.iter().all(|machine| locked.contains(machine)) {
                return Ok(transaction);
            }
            transaction.rollback().await.map_err(database)?;
        }
        Err(records::conflict(
            "reviews naming this record kept changing while it was forgotten; forget it again",
        ))
    }
}

pub(in crate::history) async fn bump(
    connection: &mut PgConnection,
    identity: &Identity,
) -> Result<(), AppError> {
    sqlx::query(
        "UPDATE mash.record_state SET revision=revision+1 WHERE group_id=$1 AND node_id=$2",
    )
    .bind(&identity.group_id)
    .bind(&identity.node_id)
    .execute(&mut *connection)
    .await
    .map_err(database)?;
    crate::history::projects::lookup::refresh(connection, &identity.group_id).await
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

/// The other machines holding reviews that name any of `ids`, this
/// machine's records, as the other record of a pair: the machines whose
/// locks a forget of them takes, with its own, in machine order.
pub(in crate::history) async fn naming(
    connection: &mut PgConnection,
    identity: &Identity,
    ids: &[String],
) -> Result<Vec<String>, AppError> {
    sqlx::query_scalar("SELECT DISTINCT node_id FROM mash.record_reviews WHERE group_id=$1 AND related_node=$2 AND related_id=ANY($3) ORDER BY node_id")
        .bind(&identity.group_id).bind(&identity.node_id).bind(ids)
        .fetch_all(connection).await.map_err(database)
}

/// Remove a record and everything that names it. False, changing nothing,
/// when a review on a machine outside `locked` names it: the forget must
/// start over with that machine locked.
pub(in crate::history) async fn purge(
    connection: &mut PgConnection,
    identity: &Identity,
    id: &str,
    locked: &[String],
) -> Result<bool, AppError> {
    let others = naming(connection, identity, &[id.to_owned()]).await?;
    if others.iter().any(|other| !locked.contains(other)) {
        return Ok(false);
    }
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
    // record of a pair, on its machine or another, each under a lock this
    // transaction holds.
    sqlx::query(
        "DELETE FROM mash.record_reviews WHERE group_id=$1 AND COALESCE(related_node,node_id)=$2 AND related_id=$3",
    )
    .bind(&identity.group_id)
    .bind(&identity.node_id)
    .bind(id)
    .execute(&mut *connection)
    .await
    .map_err(database)?;
    // Another machine's record now reads without the review naming this
    // one; its record revision says so, as a review's own write does.
    if !others.is_empty() {
        sqlx::query("UPDATE mash.record_state SET revision=revision+1 WHERE group_id=$1 AND node_id=ANY($2)")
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
    crate::history::projects::prune(connection, &identity.group_id).await?;
    Ok(true)
}
