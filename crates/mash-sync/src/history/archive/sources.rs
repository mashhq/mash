use super::{
    format::{Frame, Writer},
    invalid,
};
use crate::history::value::JsonText;
use crate::{AppError, history::database, shared::server::Identity};
use sqlx::{AssertSqlSafe, PgConnection};

pub(super) async fn export(
    connection: &mut PgConnection,
    identity: &Identity,
    writer: &mut Writer,
) -> Result<(), AppError> {
    for sql in [
        "SELECT json_build_object('type','source','source',json_build_object('provider',provider,'key',source_key),'metadata',metadata,'stamp',stamp) FROM mash.source_contributions WHERE group_id=$1 AND node_id=$2 ORDER BY provider,source_key",
        "SELECT json_build_object('type','source_message','source',json_build_object('provider',provider,'key',source_key),'ordinal',ordinal,'message',message) FROM mash.source_messages WHERE group_id=$1 AND node_id=$2 ORDER BY provider,source_key,ordinal",
        "SELECT jsonb_build_object('type','lineage','source',jsonb_build_object('provider',provider,'key',source_key),'message_id',message_id,'parent_id',parent_id) FROM mash.source_lineage WHERE group_id=$1 AND node_id=$2 ORDER BY provider,source_key,message_id",
        // Each agent's latest scan of everything, which decides its coverage,
        // incomplete when a narrower scan since did not finish (`head.rs`).
        "SELECT jsonb_build_object('type','scan','provider',provider,'interpretation_version',interpretation_version,'authoritative',authoritative,'cutoff_modified_ns',cutoff_modified_ns,'complete',complete AND NOT EXISTS(SELECT 1 FROM mash.ingestion_scans n WHERE n.group_id=s.group_id AND n.node_id=s.node_id AND n.provider=s.provider AND n.selection<>'everything' AND n.complete=false AND n.start_sequence>s.start_sequence)) FROM (SELECT DISTINCT ON(provider) * FROM mash.ingestion_scans WHERE group_id=$1 AND node_id=$2 AND selection='everything' ORDER BY provider,start_sequence DESC) s",
        "SELECT jsonb_build_object('type','rejection','source',jsonb_build_object('provider',provider,'key',source_key),'modified_ns',modified_ns) FROM mash.source_rejections WHERE group_id=$1 AND node_id=$2 ORDER BY provider,source_key",
    ] {
        super::exporting::rows(connection, identity, writer, sql).await?;
    }
    Ok(())
}

pub(super) async fn import(
    connection: &mut PgConnection,
    identity: &Identity,
    frame: &Frame,
) -> Result<(), AppError> {
    validate(frame)?;
    if let Frame::SourceMessage { message, .. } = frame {
        for attachment in &message.attachments {
            if let crate::attachments::Source::Retained { metadata } = attachment {
                super::importing::validate_blob(connection, identity, metadata).await?;
            }
        }
    }
    // Each fixed projection reads only this typed frame. The authenticated
    // machine scope is bound independently and never accepted from the file.
    let sql = match frame {
        Frame::Source {
            source,
            metadata,
            stamp,
        } => {
            sqlx::query("INSERT INTO mash.source_contributions(group_id,node_id,provider,source_key,chat_id,metadata,stamp,modified_ns,interpretation_version) VALUES($1,$2,$3,$4,$5,$6,$7,$8,$9)")
                .bind(&identity.group_id).bind(&identity.node_id).bind(source.provider.as_str()).bind(&source.key)
                .bind(metadata.as_ref().map(|chat| &chat.id)).bind(metadata.as_ref().map(JsonText))
                .bind(sqlx::types::Json(stamp)).bind(stamp.modified_ns).bind(i64::from(stamp.interpretation_version))
                .execute(connection).await.map_err(database)?;
            return Ok(());
        }
        Frame::SourceMessage {
            source,
            ordinal,
            message,
        } => {
            sqlx::query("INSERT INTO mash.source_messages(group_id,node_id,provider,source_key,ordinal,message_id,message,attachment_digests) VALUES($1,$2,$3,$4,$5,$6,$7,$8)")
                .bind(&identity.group_id).bind(&identity.node_id).bind(source.provider.as_str()).bind(&source.key)
                .bind(ordinal).bind(&message.id).bind(JsonText(message))
                .bind(crate::history::value::attachment_digests(message))
                .execute(connection).await.map_err(database)?;
            return Ok(());
        }
        Frame::Lineage { .. } => {
            "INSERT INTO mash.source_lineage(group_id,node_id,provider,source_key,message_id,parent_id) SELECT $1,$2,$3#>>'{source,provider}',$3#>>'{source,key}',$3->>'message_id',$3->>'parent_id'"
        }
        Frame::Scan { .. } => {
            "INSERT INTO mash.ingestion_scans(group_id,node_id,id,provider,interpretation_version,authoritative,cutoff_modified_ns,complete,start_sequence) SELECT $1,$2,'archive/'||($3->>'provider'),$3->>'provider',($3->>'interpretation_version')::integer,($3->>'authoritative')::boolean,($3->>'cutoff_modified_ns')::bigint,($3->>'complete')::boolean,0"
        }
        Frame::Rejection { .. } => {
            "INSERT INTO mash.source_rejections(group_id,node_id,provider,source_key,modified_ns) SELECT $1,$2,$3#>>'{source,provider}',$3#>>'{source,key}',($3->>'modified_ns')::bigint"
        }
        _ => return Err(invalid("unexpected source row")),
    };
    sqlx::query(AssertSqlSafe(sql))
        .bind(&identity.group_id)
        .bind(&identity.node_id)
        .bind(JsonText(frame))
        .execute(connection)
        .await
        .map_err(database)?;
    Ok(())
}

fn validate(frame: &Frame) -> Result<(), AppError> {
    use mash_silver::ingestion::{Command, Upload};
    let command = match frame {
        Frame::Source {
            source,
            stamp,
            metadata,
        } => {
            if source.key.len() != 64
                || !source.key.bytes().all(|byte| byte.is_ascii_hexdigit())
                || stamp.modified_ns < 0
                || stamp.fingerprint.len() > 4096
            {
                return Err(invalid("invalid retained source stamp"));
            }
            if let Some(chat) = metadata {
                crate::shared::validation::valid_id(&chat.id)?;
            }
            None
        }
        Frame::SourceMessage {
            message, ordinal, ..
        } => {
            if *ordinal < 0 {
                return Err(invalid("negative source ordinal"));
            }
            Some(Command::AppendMessages {
                attempt: "archive".into(),
                offset: u64::try_from(*ordinal).map_err(|_| invalid("negative source ordinal"))?,
                messages: vec![message.clone()],
            })
        }
        Frame::Lineage {
            message_id,
            parent_id,
            ..
        } => Some(Command::AppendLineage {
            attempt: "archive".into(),
            parents: [(message_id.clone(), parent_id.clone())].into(),
        }),
        Frame::Scan {
            interpretation_version,
            ..
        } if *interpretation_version == 0 => return Err(invalid("invalid interpretation version")),
        _ => None,
    };
    if let Some(command) = command {
        Upload::new("archive".into(), 1, command)?.validate()?;
    }
    Ok(())
}

pub(super) async fn preserve_unknown_coverage(
    connection: &mut PgConnection,
    identity: &Identity,
    header: &super::format::Header,
) -> Result<(), AppError> {
    if header
        .coverage
        .as_ref()
        .is_some_and(mash_silver::certificate::Certificate::is_complete)
    {
        return Ok(());
    }
    // Historical captures may have canonical chats without discovery evidence.
    // Retain that gap per provider until a fresh scan actually observes it.
    let (agents, versions) = crate::history::interpretation::current();
    sqlx::query("INSERT INTO mash.ingestion_scans(group_id,node_id,id,provider,interpretation_version,authoritative,complete,start_sequence) SELECT DISTINCT c.group_id,c.node_id,'archive/unknown/'||c.provider,c.provider,COALESCE(v.version,$5),false,false,0 FROM mash.chats c LEFT JOIN unnest($3::text[],$4::bigint[]) v(provider,version) ON v.provider=c.provider WHERE c.group_id=$1 AND c.node_id=$2 AND NOT EXISTS(SELECT 1 FROM mash.ingestion_scans s WHERE s.group_id=c.group_id AND s.node_id=c.node_id AND s.provider=c.provider)")
        .bind(&identity.group_id).bind(&identity.node_id).bind(&agents).bind(&versions).bind(i64::from(mash_silver::certificate::SHARED_INTERPRETATION)).execute(connection).await.map_err(database)?;
    Ok(())
}
