use super::{AppError, Identity, PgConnection, Row, Writer, database, records};
use crate::history::archive::format::Frame;
use futures_util::TryStreamExt;
use sqlx::types::Json;

#[derive(sqlx::FromRow)]
struct Evidence {
    record_id: String,
    revision: i64,
    position: i32,
    chat_id: String,
    message_id: String,
    fingerprint: String,
    #[sqlx(try_from = "crate::history::value::Utf8")]
    quote: String,
    purpose: Option<Json<records::EvidenceUse>>,
    source_role: Option<String>,
}

pub(super) async fn export(
    connection: &mut PgConnection,
    identity: &Identity,
    writer: &mut Writer,
) -> Result<(), AppError> {
    let mut rows = sqlx::query_as::<_, Evidence>("SELECT record_id,revision,position,chat_id,message_id,fingerprint,quote,to_json(purpose) AS purpose,source_role FROM mash.record_evidence WHERE group_id=$1 AND node_id=$2 ORDER BY record_id,revision,position")
        .bind(&identity.group_id).bind(&identity.node_id).fetch(connection);
    while let Some(row) = rows.try_next().await.map_err(database)? {
        writer
            .write(&Frame::Memory {
                row: Row::Evidence {
                    id: row.record_id,
                    revision: row.revision,
                    position: i64::from(row.position),
                    source: records::Evidence {
                        chat_id: row.chat_id,
                        message_id: row.message_id,
                        fingerprint: row.fingerprint,
                        quote: row.quote,
                        purpose: row.purpose.map(|value| value.0),
                        source_role: row.source_role.map(crate::role::Role::from),
                    },
                },
            })
            .await?;
    }
    Ok(())
}
