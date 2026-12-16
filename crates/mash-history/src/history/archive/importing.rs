use super::{
    format::{Frame, Header, Reader},
    invalid, io_error, protocol,
};
use crate::{
    AppError,
    history::{Head, HistoryStore, database, writing},
    shared::{
        protocol::{ChatRecord, MessageRecord},
        server::Identity,
    },
};
use base64::{Engine as _, engine::general_purpose::STANDARD};
use sqlx::{PgConnection, types::Json};
use std::path::Path;

impl HistoryStore {
    /// Atomically restore a sensitive archive to an untouched admitted machine.
    /// A retry with the same operation and digest returns its committed receipt.
    pub async fn import_archive(
        &self,
        identity: &Identity,
        request: &protocol::Import,
        path: &Path,
    ) -> Result<protocol::Receipt, AppError> {
        request.validate()?;
        let file = tokio::fs::File::open(path).await.map_err(io_error)?;
        if file.metadata().await.map_err(io_error)?.len() > protocol::MAX_ARCHIVE_BYTES {
            return Err(invalid("archive exceeds the total size limit"));
        }
        // Every chat and message of the archive is written in this one
        // transaction, so its statements run under the bulk limit.
        let mut transaction = self.write_bulk(identity).await?;
        crate::history::locks::lock_records(&mut transaction, identity, Vec::new()).await?;
        let previous: Option<(String,Json<protocol::Receipt>)> = sqlx::query_as("SELECT request_digest,result FROM mash.archive_imports WHERE group_id=$1 AND node_id=$2 AND operation_id=$3")
            .bind(&identity.group_id).bind(&identity.node_id).bind(&request.operation_id).fetch_optional(&mut *transaction).await.map_err(database)?;
        if let Some((digest, receipt)) = previous {
            if digest != request.digest {
                return Err(invalid(
                    "import operation was reused with a different digest",
                ));
            }
            return Ok(receipt.0);
        }
        pristine(&mut transaction, identity).await?;
        crate::history::projects::lookup::lock(&mut transaction, &identity.group_id).await?;
        let mut reader = Reader::new(file);
        let Frame::Header(header) = reader.next().await? else {
            return Err(invalid("header must be first"));
        };
        validate_header(&header)?;
        let (chats, messages) = restore(&mut transaction, identity, &header, &mut reader).await?;
        reader.finish(&request.digest).await?;
        crate::history::projects::lookup::refresh(&mut transaction, &identity.group_id).await?;
        super::memory::verify(&mut transaction, identity).await?;
        validate_history(&mut transaction, identity).await?;
        super::sources::preserve_unknown_coverage(&mut transaction, identity, &header).await?;
        sqlx::query("UPDATE mash.machines SET record_owner=$3 WHERE group_id=$1 AND node_id=$2")
            .bind(&identity.group_id)
            .bind(&identity.node_id)
            .bind(&header.record_owner)
            .execute(&mut *transaction)
            .await
            .map_err(database)?;
        sqlx::query("UPDATE mash.record_state SET revision=$3 WHERE group_id=$1 AND node_id=$2")
            .bind(&identity.group_id)
            .bind(&identity.node_id)
            .bind(header.record_revision)
            .execute(&mut *transaction)
            .await
            .map_err(database)?;
        crate::history::ingestion::head::commit(&mut transaction, identity, 1, true).await?;
        let Json(mut head): Json<Head> =
            sqlx::query_scalar("SELECT head FROM mash.machines WHERE group_id=$1 AND node_id=$2")
                .bind(&identity.group_id)
                .bind(&identity.node_id)
                .fetch_one(&mut *transaction)
                .await
                .map_err(database)?;
        // The imported observation remains truthful even for older captures
        // whose exact interpretation or completeness cannot be reconstructed.
        head.source_coverage = header.coverage.map(|mut coverage| {
            coverage.revision = 1;
            coverage
        });
        writing::put_head(&mut transaction, identity, &head).await?;
        let receipt = protocol::Receipt {
            operation_id: request.operation_id.clone(),
            digest: request.digest.clone(),
            instance: head.instance,
            revision: 1,
            chats,
            messages,
        };
        sqlx::query("INSERT INTO mash.archive_imports(group_id,node_id,operation_id,request_digest,result) VALUES($1,$2,$3,$4,$5)")
            .bind(&identity.group_id).bind(&identity.node_id).bind(&request.operation_id).bind(&request.digest).bind(Json(&receipt))
            .execute(&mut *transaction).await.map_err(database)?;
        transaction.commit().await.map_err(database)?;
        Ok(receipt)
    }
}

async fn pristine(connection: &mut PgConnection, identity: &Identity) -> Result<(), AppError> {
    let pristine: bool = sqlx::query_scalar("SELECT revision=0 AND (SELECT revision FROM mash.record_state r WHERE r.group_id=$1 AND r.node_id=$2)=0 AND ingestion_sequence=0 AND ingestion_instance IS NULL AND head IS NULL AND NOT EXISTS(SELECT 1 FROM mash.chats WHERE group_id=$1 AND node_id=$2) AND NOT EXISTS(SELECT 1 FROM mash.records WHERE group_id=$1 AND node_id=$2) AND NOT EXISTS(SELECT 1 FROM mash.tombstones WHERE group_id=$1 AND node_id=$2) AND NOT EXISTS(SELECT 1 FROM mash.source_contributions WHERE group_id=$1 AND node_id=$2) AND NOT EXISTS(SELECT 1 FROM mash.ingestion_scans WHERE group_id=$1 AND node_id=$2) FROM mash.machines WHERE group_id=$1 AND node_id=$2")
        .bind(&identity.group_id).bind(&identity.node_id).fetch_one(connection).await.map_err(database)?;
    if !pristine {
        return Err(AppError::usage(
            "archive import requires an untouched machine with no prior ingestion or memory writes",
        ));
    }
    Ok(())
}

fn validate_header(header: &Header) -> Result<(), AppError> {
    crate::shared::validation::valid_id(&header.source_instance)?;
    crate::shared::validation::valid_id(&header.record_owner)?;
    // Every earlier format still imports; its chats' projects are then
    // resolved by the rules alone, as they were before it was written.
    if !(1..=protocol::FORMAT_VERSION).contains(&header.format_version)
        || header.revision < 0
        || header.record_revision < 0
        || header.coverage.as_ref().is_some_and(|coverage| {
            coverage.interpretation_version == 0
                || (coverage.is_complete() && coverage.rejected_sources != 0)
        })
    {
        return Err(invalid("unsupported format or inconsistent header"));
    }
    Ok(())
}

struct CurrentChat {
    chat: ChatRecord,
    write: writing::ChatWrite,
    ordinal: i64,
}

async fn close_chat(
    connection: &mut PgConnection,
    identity: &Identity,
    current: &mut Option<CurrentChat>,
) -> Result<(), AppError> {
    if let Some(current) = current.take() {
        Box::pin(current.write.finish(connection, identity, &current.chat)).await?;
    }
    Ok(())
}

async fn restore(
    connection: &mut PgConnection,
    identity: &Identity,
    header: &Header,
    reader: &mut Reader,
) -> Result<(u64, u64), AppError> {
    let mut current: Option<CurrentChat> = None;
    let mut last_chat = String::new();
    let mut phase = 0;
    let mut messages = 0_u64;
    let mut analyze_at = FIRST_STATISTICS;
    loop {
        let frame = reader.next().await?;
        validate_frame_version(&frame, header.format_version)?;
        let next_phase = order(&frame)?;
        if next_phase < phase {
            return Err(invalid("rows are out of dependency order"));
        }
        phase = next_phase;
        if !matches!(frame, Frame::Message { .. }) {
            refresh_statistics(connection, messages, &mut analyze_at).await?;
            close_chat(connection, identity, &mut current).await?;
        }
        match frame {
            Frame::Chat {
                chat,
                ssh_copy,
                source_session,
                main_project,
            } => {
                if chat.id <= last_chat {
                    return Err(invalid("chat IDs must be unique and ordered"));
                }
                last_chat.clone_from(&chat.id);
                let write = writing::begin_chat(connection, identity, &chat)
                    .await?
                    .ok_or_else(|| invalid("chat is forgotten"))?;
                if main_project
                    .as_deref()
                    .is_some_and(|folder| mash_model::project::folder(folder).is_none())
                {
                    return Err(invalid("invalid main checkout"));
                }
                sqlx::query("UPDATE mash.chats SET ssh_copy=$4,source_session=$5,main_project=$6 WHERE group_id=$1 AND node_id=$2 AND id=$3")
                    .bind(&identity.group_id).bind(&identity.node_id).bind(&chat.id).bind(ssh_copy).bind(source_session).bind(main_project.as_deref().map(str::as_bytes)).execute(&mut *connection).await.map_err(database)?;
                current = Some(CurrentChat {
                    chat,
                    write,
                    ordinal: 0,
                });
            }
            Frame::Message { message } => {
                let current = current
                    .as_mut()
                    .ok_or_else(|| invalid("message has no preceding chat"))?;
                if message.ordinal != current.ordinal
                    || message.generation.is_some()
                    || message.vector.is_some()
                {
                    return Err(invalid(
                        "invalid canonical message order or derived search data",
                    ));
                }
                validate_attachments(connection, identity, &message).await?;
                Box::pin(
                    current
                        .write
                        .message(connection, identity, &current.chat, &message),
                )
                .await?;
                current.ordinal += 1;
                messages += 1;
            }
            Frame::Attachment { digest, data } => {
                attachment(connection, identity, &digest, &data).await?;
            }
            Frame::Tombstone {
                provider,
                chat_id,
                forgotten_at,
            } => {
                crate::shared::validation::valid_id(&chat_id)?;
                sqlx::query("INSERT INTO mash.tombstones(group_id,node_id,provider,chat_id,forgotten_at) VALUES($1,$2,$3,$4,$5)")
                    .bind(&identity.group_id).bind(&identity.node_id).bind(provider.as_str()).bind(chat_id).bind(forgotten_at).execute(&mut *connection).await.map_err(database)?;
            }
            Frame::Memory { row } => {
                super::memory::import(connection, identity, &header.record_owner, &row).await?;
            }
            frame @ (Frame::Project { .. } | Frame::ProjectAlias { .. }) => {
                super::projects::import(connection, identity, &frame).await?;
            }
            Frame::End {
                chats, messages, ..
            } => return Ok((chats, messages)),
            Frame::Header(_) => return Err(invalid("duplicate header")),
            frame => super::sources::import(connection, identity, &frame).await?,
        }
    }
}

fn validate_frame_version(frame: &Frame, version: u32) -> Result<(), AppError> {
    if version < 2 && matches!(frame, Frame::Project { .. } | Frame::ProjectAlias { .. }) {
        return Err(invalid("format 1 has no projects"));
    }
    let provenance = match frame {
        Frame::Chat { chat, .. } => chat.delivery.is_some(),
        Frame::Message { message } => message.source.is_some(),
        Frame::Source { metadata, .. } => metadata
            .as_ref()
            .is_some_and(|chat| chat.delivery.is_some()),
        Frame::SourceMessage { message, .. } => message.source.is_some(),
        _ => false,
    };
    if version < 3 && provenance {
        return Err(invalid("source provenance needs archive format 3"));
    }
    Ok(())
}

/// Messages restored before the first statistics refresh. Until then every
/// per-chat read is planned as if the machine had no rows and reads all of
/// them, so the interval is the size at which that stops being cheap.
pub(super) const FIRST_STATISTICS: u64 = 1_000;

pub(super) async fn refresh_statistics(
    connection: &mut PgConnection,
    messages: u64,
    analyze_at: &mut u64,
) -> Result<(), AppError> {
    if messages < *analyze_at {
        return Ok(());
    }
    // Autovacuum cannot see this transaction's growing archive, and statistics
    // taken before the machine had rows do not describe it. Each chat's
    // derivation reads `message_details`, which joins messages to their
    // payloads. A table left out here keeps its earlier estimate, and that join
    // then reads the whole machine for every message instead of one row by key.
    // Cover every table those statements read, with geometrically increasing
    // intervals to bound maintenance work for large atomic imports.
    sqlx::query("ANALYZE mash.messages, mash.message_payloads, mash.turns, mash.tool_activity")
        .execute(connection)
        .await
        .map_err(database)?;
    *analyze_at = messages.saturating_mul(2);
    Ok(())
}

fn order(frame: &Frame) -> Result<u8, AppError> {
    Ok(match frame {
        Frame::Attachment { .. } => 0,
        Frame::Chat { .. } | Frame::Message { .. } => 1,
        Frame::Tombstone { .. } => 2,
        Frame::Source { .. } => 3,
        Frame::SourceMessage { .. } => 4,
        Frame::Lineage { .. } => 5,
        Frame::Scan { .. } => 6,
        Frame::Rejection { .. } => 7,
        Frame::Memory { .. } => 8,
        Frame::Project { .. } => 9,
        Frame::ProjectAlias { .. } => 10,
        Frame::End { .. } => 11,
        Frame::Header(_) => return Err(invalid("duplicate header")),
    })
}

async fn attachment(
    connection: &mut PgConnection,
    identity: &Identity,
    digest: &str,
    data: &str,
) -> Result<(), AppError> {
    let bytes = STANDARD
        .decode(data)
        .map_err(|_| invalid("invalid attachment encoding"))?;
    if bytes.len() > 4 * 1024 * 1024 || blake3::hash(&bytes).to_hex().as_str() != digest {
        return Err(invalid("invalid attachment digest or size"));
    }
    sqlx::query(
        "INSERT INTO mash.attachments(group_id,node_id,digest,content) VALUES($1,$2,$3,$4)",
    )
    .bind(&identity.group_id)
    .bind(&identity.node_id)
    .bind(digest)
    .bind(bytes)
    .execute(connection)
    .await
    .map_err(database)?;
    Ok(())
}

async fn validate_attachments(
    connection: &mut PgConnection,
    identity: &Identity,
    message: &MessageRecord,
) -> Result<(), AppError> {
    for metadata in &message.attachments {
        validate_blob(connection, identity, metadata).await?;
    }
    Ok(())
}

pub(super) async fn validate_blob(
    connection: &mut PgConnection,
    identity: &Identity,
    metadata: &crate::attachments::Metadata,
) -> Result<(), AppError> {
    if metadata.availability != crate::attachments::Availability::Retained {
        return Ok(());
    }
    let bytes: Vec<u8> = sqlx::query_scalar(
        "SELECT content FROM mash.attachments WHERE group_id=$1 AND node_id=$2 AND digest=$3",
    )
    .bind(&identity.group_id)
    .bind(&identity.node_id)
    .bind(&metadata.digest)
    .fetch_optional(&mut *connection)
    .await
    .map_err(database)?
    .ok_or_else(|| invalid("message references an unavailable attachment"))?;
    crate::attachments::encode_retained(metadata, bytes)?;
    Ok(())
}

async fn validate_history(
    connection: &mut PgConnection,
    identity: &Identity,
) -> Result<(), AppError> {
    let invalid: bool = sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM mash.tombstones t JOIN mash.chats c USING(group_id,node_id) WHERE t.group_id=$1 AND t.node_id=$2 AND t.chat_id=c.id AND t.provider=c.provider) OR EXISTS(SELECT 1 FROM mash.source_contributions s LEFT JOIN mash.chats c ON c.group_id=s.group_id AND c.node_id=s.node_id AND c.id=s.chat_id AND c.provider=s.provider WHERE s.group_id=$1 AND s.node_id=$2 AND s.chat_id IS NOT NULL AND c.id IS NULL)")
        .bind(&identity.group_id).bind(&identity.node_id).fetch_one(connection).await.map_err(database)?;
    if invalid {
        return Err(super::invalid(
            "source contributions or tombstones contradict canonical chats",
        ));
    }
    Ok(())
}
