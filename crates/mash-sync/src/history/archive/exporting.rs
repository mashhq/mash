use super::{
    format::{Frame, Header, Writer},
    io_error, protocol,
};
use crate::{
    AppError,
    history::{
        Head, HistoryStore, database,
        rows::{ChatRow, MessageRow},
    },
    shared::server::Identity,
};
use futures_util::TryStreamExt;
use sqlx::{AssertSqlSafe, PgConnection, types::Json};
use std::path::Path;

impl HistoryStore {
    /// Create a new sensitive archive file from one consistent machine snapshot.
    pub async fn export_archive(
        &self,
        identity: &Identity,
        path: &Path,
    ) -> Result<protocol::Manifest, AppError> {
        let mut options = tokio::fs::OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        options.mode(0o600);
        let file = options.open(path).await.map_err(io_error)?;
        let result = export(self, identity, Writer::new(file)).await;
        if result.is_err() {
            let _ = tokio::fs::remove_file(path).await;
        }
        result
    }
}

async fn export(
    store: &HistoryStore,
    identity: &Identity,
    mut writer: Writer,
) -> Result<protocol::Manifest, AppError> {
    let mut transaction = store.pool.begin().await.map_err(database)?;
    sqlx::query("SET TRANSACTION ISOLATION LEVEL REPEATABLE READ READ ONLY")
        .execute(&mut *transaction)
        .await
        .map_err(database)?;
    // Each chat's messages are read, and written to the file, as one
    // statement, so a large chat's needs the bulk limit.
    crate::history::bulk_limits(&mut transaction).await?;
    let (instance, revision, owner, record_revision, head): (String,i64,String,i64,Option<Json<Head>>) = sqlx::query_as("SELECT instance,revision,record_owner,record_revision,head FROM mash.machines WHERE group_id=$1 AND node_id=$2")
        .bind(&identity.group_id).bind(&identity.node_id).fetch_one(&mut *transaction).await.map_err(database)?;
    writer
        .write(&Frame::Header(Header {
            format_version: protocol::FORMAT_VERSION,
            source_instance: instance,
            revision,
            record_owner: owner,
            record_revision,
            coverage: head.and_then(|head| head.0.source_silver),
        }))
        .await?;
    rows(&mut transaction, identity, &mut writer, "SELECT jsonb_build_object('type','attachment','digest',digest,'data',replace(encode(content,'base64'),E'\\n','')) FROM mash.attachments WHERE group_id=$1 AND node_id=$2 ORDER BY digest").await?;
    chats(&mut transaction, identity, &mut writer).await?;
    rows(&mut transaction, identity, &mut writer, "SELECT jsonb_build_object('type','tombstone','provider',provider,'chat_id',chat_id,'forgotten_at',forgotten_at) FROM mash.tombstones WHERE group_id=$1 AND node_id=$2 ORDER BY provider,chat_id").await?;
    super::sources::export(&mut transaction, identity, &mut writer).await?;
    super::memory::export(&mut transaction, identity, &mut writer).await?;
    super::projects::export(&mut transaction, identity, &mut writer).await?;
    transaction.commit().await.map_err(database)?;
    writer.finish().await
}

async fn chats(
    connection: &mut PgConnection,
    identity: &Identity,
    writer: &mut Writer,
) -> Result<(), AppError> {
    let mut after = String::new();
    loop {
        let row: Option<ChatRow> = sqlx::query_as("SELECT id,provider,title,project,repository,created_at,updated_at,enrichment,subagent,started,started_via FROM mash.chats WHERE group_id=$1 AND node_id=$2 AND id>$3 ORDER BY id LIMIT 1")
            .bind(&identity.group_id).bind(&identity.node_id).bind(&after).fetch_optional(&mut *connection).await.map_err(database)?;
        let Some(row) = row else { break };
        after.clone_from(&row.id);
        let (ssh_copy, source_session, main_project): (bool,Option<String>,Option<Vec<u8>>) = sqlx::query_as("SELECT ssh_copy,source_session,main_project FROM mash.chats WHERE group_id=$1 AND node_id=$2 AND id=$3")
            .bind(&identity.group_id).bind(&identity.node_id).bind(&after).fetch_one(&mut *connection).await.map_err(database)?;
        writer
            .write(&Frame::Chat {
                chat: row.try_into()?,
                ssh_copy,
                source_session,
                main_project: main_project.and_then(|bytes| String::from_utf8(bytes).ok()),
            })
            .await?;
        let mut messages = sqlx::query_as::<_, MessageRow>("SELECT id,chat_id,ordinal,role,context_parent,content,projection,created_at,tools,attachments,origin FROM mash.message_details WHERE group_id=$1 AND node_id=$2 AND chat_id=$3 ORDER BY ordinal")
            .bind(&identity.group_id).bind(&identity.node_id).bind(&after).fetch(&mut *connection);
        while let Some(row) = messages.try_next().await.map_err(database)? {
            writer
                .write(&Frame::Message {
                    message: row.into(),
                })
                .await?;
        }
    }
    Ok(())
}

/// SQL comes exclusively from fixed projections in this archive module. Every
/// projection deserializes into the versioned typed archive before writing.
pub(super) async fn rows(
    connection: &mut PgConnection,
    identity: &Identity,
    writer: &mut Writer,
    sql: &'static str,
) -> Result<(), AppError> {
    let mut stream = sqlx::query_scalar::<_, Json<Frame>>(AssertSqlSafe(sql))
        .bind(&identity.group_id)
        .bind(&identity.node_id)
        .fetch(connection);
    while let Some(frame) = stream.try_next().await.map_err(database)? {
        writer.write(&frame.0).await?;
    }
    Ok(())
}
