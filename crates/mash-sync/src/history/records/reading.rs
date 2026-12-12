use super::{AppError, Identity, PgConnection, database, records};
use sqlx::types::Json;

pub(super) async fn read(
    connection: &mut PgConnection,
    identity: &Identity,
    request: &records::Get,
) -> Result<records::Record, AppError> {
    records::bounded(&request.id, 512, "record ID")?;
    let limit = request.limit.unwrap_or(8);
    if !(1..=20).contains(&limit)
        || request.before_revision.is_some_and(|value| value < 1)
        || (!request.history && (request.before_revision.is_some() || request.limit.is_some()))
        || request.link_offset > 100_000
    {
        return Err(AppError::usage(
            "history pagination requires history=true, limit 1..20 and a positive before_revision; link_offset must be at most 100000",
        ));
    }
    let (owner, scope, current_revision, project): (String,String,i64,Option<String>) = sqlx::query_as("SELECT owner,scope,revision,project_id FROM mash.records WHERE group_id=$1 AND node_id=$2 AND id=$3 AND NOT forgotten")
        .bind(&identity.group_id).bind(&identity.node_id).bind(&request.id).fetch_optional(&mut *connection).await.map_err(database)?
        .ok_or_else(|| AppError::usage("record does not exist or was forgotten"))?;
    let rows: Vec<(i64,Json<records::Body>,i64)> = sqlx::query_as("SELECT revision,body,recorded_at FROM mash.record_revisions WHERE group_id=$1 AND node_id=$2 AND record_id=$3 AND ($4 OR revision=$5) AND ($6::bigint IS NULL OR revision<$6) ORDER BY revision DESC LIMIT $7")
        .bind(&identity.group_id).bind(&identity.node_id).bind(&request.id).bind(request.history).bind(current_revision)
        .bind(request.before_revision).bind(i64::try_from(limit+1).unwrap_or(21)).fetch_all(&mut *connection).await.map_err(database)?;
    let mut revisions: Vec<records::RecordRevision> = Vec::new();
    let mut next_before_revision = None;
    let mut bytes = 0;
    for (revision, body, recorded_at) in rows {
        if revisions.len() == limit {
            next_before_revision = revisions.last().map(|item| item.revision);
            break;
        }
        let item = super::revisions::read(
            connection,
            identity,
            &request.id,
            revision,
            body.0,
            recorded_at,
        )
        .await?;
        let size = records::encode(&item)?.len();
        if size > 15 * 1024 * 1024 {
            return Err(AppError::usage(
                "record revision exceeds the supported read size",
            ));
        }
        if bytes + size > 15 * 1024 * 1024 {
            next_before_revision = revisions.last().map(|item| item.revision);
            break;
        }
        bytes += size;
        revisions.push(item);
    }
    let rows: Vec<(String,String,Json<records::Relation>)> = sqlx::query_as("SELECT source_id,target_id,to_jsonb(relation) FROM mash.record_links WHERE group_id=$1 AND node_id=$2 AND (source_id=$3 OR target_id=$3) ORDER BY source_id,target_id,relation LIMIT 129 OFFSET $4")
        .bind(&identity.group_id).bind(&identity.node_id).bind(&request.id).bind(i64::try_from(request.link_offset).unwrap_or(100_001))
        .fetch_all(&mut *connection).await.map_err(database)?;
    let next_link_offset = (rows.len() > 128).then_some(request.link_offset + 128);
    let project = match project {
        Some(id) => {
            crate::history::projects::reference(connection, &identity.group_id, &id).await?
        }
        None => None,
    };
    let result = records::Record {
        node_id: Some(identity.node_id.clone()),
        id: request.id.clone(),
        owner,
        scope: records::decode(&scope)?,
        current_revision,
        revisions,
        links: rows
            .into_iter()
            .take(128)
            .map(|(source_id, target_id, relation)| records::Link {
                source_id,
                target_id,
                relation: relation.0,
            })
            .collect(),
        conflicted: super::conflicted(connection, identity, &request.id).await?,
        next_before_revision,
        next_link_offset,
        valid_from: None,
        valid_until: None,
        agent: None,
        matched: Vec::new(),
        reads: None,
        project,
    };
    if records::encode(&result)?.len() > 16 * 1024 * 1024 {
        return Err(AppError::usage(
            "record page exceeds the supported read size",
        ));
    }
    Ok(result)
}
