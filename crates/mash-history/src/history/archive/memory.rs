use super::{format::Writer, invalid};
use crate::{AppError, history::database, shared::server::Identity};
use mash_storage::records::{self, transfer::Row};
use sqlx::{AssertSqlSafe, PgConnection, types::Json};
mod evidence;
mod validation;
pub(super) use validation::verify;

pub(super) async fn export(
    connection: &mut PgConnection,
    identity: &Identity,
    writer: &mut Writer,
) -> Result<(), AppError> {
    for sql in [
        "SELECT json_build_object('type','memory','row',json_build_object('type','header','id',id,'owner',owner,'kind',kind,'scope',scope::json,'revision',revision,'forgotten',forgotten)) FROM mash.records WHERE group_id=$1 AND node_id=$2 ORDER BY id",
        "SELECT json_build_object('type','memory','row',CASE WHEN moved_from IS NULL THEN json_build_object('type','revision','id',record_id,'revision',revision,'body',body,'recorded_at',recorded_at) ELSE json_build_object('type','revision','id',record_id,'revision',revision,'body',body,'recorded_at',recorded_at,'moved_from',moved_from::json) END) FROM mash.record_revisions WHERE group_id=$1 AND node_id=$2 ORDER BY record_id,revision",
        "SELECT jsonb_build_object('type','memory','row',jsonb_build_object('type','link','link',jsonb_build_object('source_id',source_id,'target_id',target_id,'relation',relation))) FROM mash.record_links WHERE group_id=$1 AND node_id=$2 ORDER BY source_id,target_id,relation",
        "SELECT jsonb_build_object('type','memory','row',jsonb_build_object('type','confirmation','id',record_id,'revision',revision,'message_id',message_id,'confirmed_at',confirmed_at)) FROM mash.record_confirmations WHERE group_id=$1 AND node_id=$2 ORDER BY record_id,revision,message_id",
        "SELECT jsonb_build_object('type','memory','row',jsonb_build_object('type','review','id',record_id,'revision',revision,'action',action,'related_id',related_id,'related_revision',related_revision,'reviewed_at',reviewed_at,'reviewer',nullif(reviewer_node,node_id),'via',via,'evidence_chat',evidence_chat,'evidence_message',evidence_message,'operation_id',operation_id)||CASE WHEN related_node IS NULL THEN '{}'::jsonb ELSE jsonb_build_object('related_node',related_node) END) FROM mash.record_reviews WHERE group_id=$1 AND node_id=$2 ORDER BY record_id,revision,action,related_node NULLS FIRST,related_id",
        "SELECT jsonb_build_object('type','memory','row',jsonb_build_object('type','operation','id',operation_id,'digest',request_digest,'result',result)) FROM mash.record_operations WHERE group_id=$1 AND node_id=$2 ORDER BY operation_id",
        "SELECT jsonb_build_object('type','memory','row',jsonb_build_object('type','extraction_operation','id',operation_id,'digest',request_digest,'result',result)) FROM mash.record_extractions WHERE group_id=$1 AND node_id=$2 ORDER BY operation_id",
        "SELECT json_build_object('type','memory','row',json_build_object('type','checkpoint','scope',scope::json,'chat_id',chat_id,'source_fingerprint',source_fingerprint)) FROM mash.record_checkpoints WHERE group_id=$1 AND node_id=$2 ORDER BY scope,chat_id",
    ] {
        super::exporting::rows(connection, identity, writer, sql).await?;
    }
    evidence::export(connection, identity, writer).await?;
    Ok(())
}

#[expect(
    clippy::too_many_lines,
    reason = "typed archive variants preserve their own canonical representations within one transaction"
)]
pub(super) async fn import(
    connection: &mut PgConnection,
    identity: &Identity,
    owner: &str,
    row: &Row,
) -> Result<(), AppError> {
    validation::row(row)?;
    let mut display = row.clone();
    display.redact(crate::redaction::Policy::ON);
    if let Row::Checkpoint {
        scope,
        chat_id,
        source_fingerprint,
    } = row
    {
        crate::history::records::validate_scope(scope)?;
        sqlx::query("INSERT INTO mash.record_checkpoints(group_id,node_id,scope,chat_id,source_fingerprint) VALUES($1,$2,$3,$4,$5)")
            .bind(&identity.group_id).bind(&identity.node_id).bind(records::encode(scope)?).bind(chat_id).bind(source_fingerprint).execute(connection).await.map_err(database)?;
        return Ok(());
    }
    if let (
        Row::Header {
            id,
            owner: row_owner,
            kind,
            scope,
            revision,
            forgotten,
        },
        Row::Header {
            scope: display_scope,
            ..
        },
    ) = (row, &display)
    {
        records::bounded(id, 512, "record ID")?;
        if row_owner != owner || scope.is_none() != *forgotten || *revision <= 0 {
            return Err(invalid("inconsistent memory header"));
        }
        if let Some(scope) = scope {
            crate::history::records::validate_scope(scope)?;
        }
        sqlx::query("INSERT INTO mash.records(group_id,node_id,id,owner,kind,scope,revision,forgotten,display_scope,analytical_nul) VALUES($1,$2,$3,$4,$5,$6,$7,$8,$9,$10)")
            .bind(&identity.group_id).bind(&identity.node_id).bind(id).bind(row_owner).bind(kind.as_str()).bind(records::encode(scope)?).bind(revision).bind(forgotten)
            .bind(records::encode(&crate::history::value::analytical_json(display_scope)?)?)
            .bind(crate::history::value::contains_nul(scope)?)
            .execute(connection).await.map_err(database)?;
        return Ok(());
    }
    let sql = match row {
        Row::Revision {
            id,
            revision,
            body,
            recorded_at,
            moved_from,
        } => {
            body.validate()?;
            crate::history::records::mutation::insert_body(
                connection,
                identity,
                id,
                *revision,
                body,
                *recorded_at,
            )
            .await?;
            if let Some(scope) = moved_from {
                crate::history::records::validate_scope(scope)?;
                sqlx::query("UPDATE mash.record_revisions SET moved_from=$5 WHERE group_id=$1 AND node_id=$2 AND record_id=$3 AND revision=$4")
                    .bind(&identity.group_id).bind(&identity.node_id).bind(id).bind(*revision).bind(records::encode(scope)?)
                    .execute(connection).await.map_err(database)?;
            }
            return Ok(());
        }
        Row::Evidence {
            id,
            revision,
            position,
            source,
        } => {
            records::bounded_text(&source.quote, 8192, "evidence quote")?;
            return crate::history::records::mutation::insert_evidence(
                connection,
                identity,
                id,
                *revision,
                usize::try_from(*position).map_err(|_| invalid("invalid evidence position"))?,
                source,
            )
            .await;
        }
        Row::Link { .. } => {
            "INSERT INTO mash.record_links(group_id,node_id,source_id,target_id,relation) SELECT $1,$2,$3#>>'{link,source_id}',$3#>>'{link,target_id}',$3#>>'{link,relation}' FROM (SELECT $4::jsonb) d"
        }
        Row::Confirmation { .. } => {
            "INSERT INTO mash.record_confirmations(group_id,node_id,record_id,revision,message_id,confirmed_at) SELECT $1,$2,$3->>'id',($3->>'revision')::bigint,$3->>'message_id',($3->>'confirmed_at')::bigint FROM (SELECT $4::jsonb) d"
        }
        // A review the archived machine wrote itself is now this machine's,
        // as is the other record of a pair on the archived machine.
        Row::Review { .. } => {
            "INSERT INTO mash.record_reviews(group_id,node_id,record_id,revision,action,related_id,related_revision,related_node,reviewed_at,reviewer_node,via,evidence_chat,evidence_message,operation_id) SELECT $1,$2,$3->>'id',($3->>'revision')::bigint,$3->>'action',$3->>'related_id',($3->>'related_revision')::bigint,nullif($3->>'related_node',$2),($3->>'reviewed_at')::bigint,coalesce($3->>'reviewer',$2),$3->>'via',$3->>'evidence_chat',$3->>'evidence_message',$3->>'operation_id' FROM (SELECT $4::jsonb) d"
        }
        Row::Operation { .. } => {
            "INSERT INTO mash.record_operations(group_id,node_id,operation_id,request_digest,result) SELECT $1,$2,$3->>'id',$3->>'digest',$3->'result' FROM (SELECT $4::jsonb) d"
        }
        Row::ExtractionOperation { .. } => {
            "INSERT INTO mash.record_extractions(group_id,node_id,operation_id,request_digest,result) SELECT $1,$2,$3->>'id',$3->>'digest',$3->'result' FROM (SELECT $4::jsonb) d"
        }
        Row::Owner { .. } | Row::Header { .. } | Row::Checkpoint { .. } => {
            return Err(invalid("unexpected memory row"));
        }
    };
    sqlx::query(AssertSqlSafe(sql))
        .bind(&identity.group_id)
        .bind(&identity.node_id)
        .bind(Json(row))
        .bind(Json(display))
        .execute(connection)
        .await
        .map_err(database)?;
    Ok(())
}
