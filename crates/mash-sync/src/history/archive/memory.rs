use super::{format::Writer, invalid};
use crate::{AppError, history::database, shared::server::Identity};
use mash_storage::records::{self, transfer::Row};
use sqlx::{AssertSqlSafe, PgConnection, types::Json};

pub(super) async fn export(
    connection: &mut PgConnection,
    identity: &Identity,
    writer: &mut Writer,
) -> Result<(), AppError> {
    for sql in [
        "SELECT jsonb_build_object('type','memory','row',jsonb_build_object('type','header','id',id,'owner',owner,'kind',kind,'scope',scope::jsonb,'revision',revision,'forgotten',forgotten)) FROM mash.records WHERE group_id=$1 AND node_id=$2 ORDER BY id",
        "SELECT jsonb_build_object('type','memory','row',jsonb_build_object('type','revision','id',record_id,'revision',revision,'body',body,'recorded_at',recorded_at)) FROM mash.record_revisions WHERE group_id=$1 AND node_id=$2 ORDER BY record_id,revision",
        "SELECT jsonb_build_object('type','memory','row',jsonb_build_object('type','evidence','id',record_id,'revision',revision,'position',position,'source',jsonb_build_object('chat_id',chat_id,'message_id',message_id,'fingerprint',fingerprint,'quote',quote,'purpose',purpose,'source_role',source_role))) FROM mash.record_evidence WHERE group_id=$1 AND node_id=$2 ORDER BY record_id,revision,position",
        "SELECT jsonb_build_object('type','memory','row',jsonb_build_object('type','link','link',jsonb_build_object('source_id',source_id,'target_id',target_id,'relation',relation))) FROM mash.record_links WHERE group_id=$1 AND node_id=$2 ORDER BY source_id,target_id,relation",
        "SELECT jsonb_build_object('type','memory','row',jsonb_build_object('type','confirmation','id',record_id,'revision',revision,'message_id',message_id,'confirmed_at',confirmed_at)) FROM mash.record_confirmations WHERE group_id=$1 AND node_id=$2 ORDER BY record_id,revision,message_id",
        "SELECT jsonb_build_object('type','memory','row',jsonb_build_object('type','operation','id',operation_id,'digest',request_digest,'result',result)) FROM mash.record_operations WHERE group_id=$1 AND node_id=$2 ORDER BY operation_id",
        "SELECT jsonb_build_object('type','memory','row',jsonb_build_object('type','extraction_operation','id',operation_id,'digest',request_digest,'result',result)) FROM mash.record_extractions WHERE group_id=$1 AND node_id=$2 ORDER BY operation_id",
        "SELECT jsonb_build_object('type','memory','row',jsonb_build_object('type','checkpoint','scope',scope::jsonb,'chat_id',chat_id,'source_fingerprint',source_fingerprint)) FROM mash.record_checkpoints WHERE group_id=$1 AND node_id=$2 ORDER BY scope,chat_id",
    ] {
        super::exporting::rows(connection, identity, writer, sql).await?;
    }
    Ok(())
}

pub(super) async fn import(
    connection: &mut PgConnection,
    identity: &Identity,
    owner: &str,
    row: &Row,
) -> Result<(), AppError> {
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
        sqlx::query("INSERT INTO mash.records(group_id,node_id,id,owner,kind,scope,revision,forgotten,display_scope) VALUES($1,$2,$3,$4,$5,$6,$7,$8,$9)")
            .bind(&identity.group_id).bind(&identity.node_id).bind(id).bind(row_owner).bind(kind.as_str()).bind(records::encode(scope)?).bind(revision).bind(forgotten).bind(records::encode(display_scope)?)
            .execute(connection).await.map_err(database)?;
        return Ok(());
    }
    let sql = match row {
        Row::Revision { body, .. } => {
            body.validate()?;
            "INSERT INTO mash.record_revisions(group_id,node_id,record_id,revision,body,recorded_at,display_body) SELECT $1,$2,$3->>'id',($3->>'revision')::bigint,$3->'body',($3->>'recorded_at')::bigint,$4->'body'"
        }
        Row::Evidence { source, .. } => {
            records::bounded(&source.quote, 8192, "evidence quote")?;
            "INSERT INTO mash.record_evidence(group_id,node_id,record_id,revision,position,chat_id,message_id,fingerprint,quote,purpose,source_role,display_quote) SELECT $1,$2,$3->>'id',($3->>'revision')::bigint,($3->>'position')::integer,$3#>>'{source,chat_id}',$3#>>'{source,message_id}',$3#>>'{source,fingerprint}',$3#>>'{source,quote}',$3#>>'{source,purpose}',$3#>>'{source,source_role}',$4#>>'{source,quote}'"
        }
        Row::Link { .. } => {
            "INSERT INTO mash.record_links(group_id,node_id,source_id,target_id,relation) SELECT $1,$2,$3#>>'{link,source_id}',$3#>>'{link,target_id}',$3#>>'{link,relation}' FROM (SELECT $4::jsonb) d"
        }
        Row::Confirmation { .. } => {
            "INSERT INTO mash.record_confirmations(group_id,node_id,record_id,revision,message_id,confirmed_at) SELECT $1,$2,$3->>'id',($3->>'revision')::bigint,$3->>'message_id',($3->>'confirmed_at')::bigint FROM (SELECT $4::jsonb) d"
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

pub(super) async fn verify(
    connection: &mut PgConnection,
    identity: &Identity,
) -> Result<(), AppError> {
    let invalid: bool = sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM mash.records r LEFT JOIN mash.record_revisions v ON v.group_id=r.group_id AND v.node_id=r.node_id AND v.record_id=r.id AND v.revision=r.revision WHERE r.group_id=$1 AND r.node_id=$2 AND ((NOT r.forgotten AND (v.record_id IS NULL OR v.body#>>'{details,kind}'<>r.kind)) OR (r.forgotten AND EXISTS(SELECT 1 FROM mash.record_revisions old WHERE old.group_id=r.group_id AND old.node_id=r.node_id AND old.record_id=r.id))))")
        .bind(&identity.group_id).bind(&identity.node_id).fetch_one(connection).await.map_err(database)?;
    if invalid {
        return Err(super::invalid(
            "memory revisions do not match their headers",
        ));
    }
    Ok(())
}
