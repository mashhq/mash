//! Bounded inserts for a chat that has no stored message rows.
use super::{Json, JsonText, Row, database};
use crate::{AppError, shared::server::Identity};
use sqlx::{Arguments, AssertSqlSafe, PgConnection, postgres::PgArguments};
use tracing::Instrument as _;

#[cfg(test)]
mod width_bench;

const MAX_ROWS: usize = 32;
const TARGET_BYTES: usize = 2 * 1024 * 1024;
const ROW_PARAMETERS: usize = 19;
const SCOPE_PARAMETERS: usize = 3;

#[derive(Default)]
pub(in crate::history::writing) struct Batch {
    arguments: PgArguments,
    rows: usize,
    bytes: usize,
    #[cfg(test)]
    limits: Option<(usize, usize)>,
}

impl Batch {
    fn limits(&self) -> (usize, usize) {
        #[cfg(test)]
        if let Some(limits) = self.limits {
            return limits;
        }
        (MAX_ROWS, TARGET_BYTES)
    }

    pub(in crate::history::writing) async fn insert(
        &mut self,
        connection: &mut PgConnection,
        identity: &Identity,
        row: &Row<'_>,
        input: &str,
    ) -> Result<(), AppError> {
        let (digest, size) = row.digest_and_size()?;
        // The serialized digest input includes raw and display values. Allow
        // room for the ordinal, digests and binary parameter framing too.
        let size = size.saturating_add(512);
        let (max_rows, target_bytes) = self.limits();
        if self.rows == max_rows || self.bytes.saturating_add(size) > target_bytes {
            Box::pin(self.flush(connection)).await?;
        }
        if size > target_bytes {
            return Box::pin(row.insert(connection, identity, &digest, input)).await;
        }
        if self.rows == 0 {
            add(&mut self.arguments, &identity.group_id)?;
            add(&mut self.arguments, &identity.node_id)?;
            add(&mut self.arguments, row.chat_id)?;
        }
        let arguments = &mut self.arguments;
        add(arguments, row.id)?;
        add(arguments, row.message.ordinal)?;
        add(arguments, row.role)?;
        add(arguments, row.context_parent)?;
        add(arguments, row.content.as_bytes())?;
        add(arguments, row.projection.as_bytes())?;
        add(arguments, row.created_at)?;
        add(arguments, JsonText(row.tools))?;
        add(arguments, JsonText(row.attachments))?;
        add(arguments, row.display_content)?;
        add(arguments, row.display_projection)?;
        add(arguments, Json(row.display_tools))?;
        add(arguments, Json(row.display_attachments))?;
        add(arguments, row.content_fingerprint)?;
        add(arguments, row.analytical_nul)?;
        add(arguments, row.origin)?;
        add(arguments, digest)?;
        add(arguments, input)?;
        add(arguments, row.source.as_ref().map(JsonText))?;
        self.rows += 1;
        self.bytes += size;
        Ok(())
    }

    pub(in crate::history::writing) async fn flush(
        &mut self,
        connection: &mut PgConnection,
    ) -> Result<(), AppError> {
        if self.rows == 0 {
            return Ok(());
        }
        let pending = std::mem::take(self);
        #[cfg(test)]
        {
            self.limits = pending.limits;
        }
        sqlx::query_with(AssertSqlSafe(statement(pending.rows)), pending.arguments)
            .persistent(self.limits().0 == pending.rows)
            .execute(connection)
            .instrument(tracing::info_span!(
                "history_insert_message_batch",
                messages = pending.rows
            ))
            .await
            .map_err(database)?;
        Ok(())
    }
}

fn add<'a, T>(arguments: &mut PgArguments, value: T) -> Result<(), AppError>
where
    T: sqlx::Encode<'a, sqlx::Postgres> + sqlx::Type<sqlx::Postgres>,
{
    arguments
        .add(value)
        .map_err(|_| AppError::internal("could not encode a canonical message batch"))
}

fn statement(rows: usize) -> String {
    let mut statement = String::from(
        "WITH incoming(id,ordinal,role,context_parent,content,projection,created_at,tools,attachments,
                       display_content,display_projection,display_tools,display_attachments,
                       content_fingerprint,analytical_nul,origin,digest,input,source) AS (VALUES ",
    );
    let mut parameter = SCOPE_PARAMETERS;
    for row in 0..rows {
        if row > 0 {
            statement.push(',');
        }
        statement.push('(');
        for column in 0..ROW_PARAMETERS {
            if column > 0 {
                statement.push(',');
            }
            parameter += 1;
            statement.push('$');
            statement.push_str(&parameter.to_string());
        }
        statement.push(')');
    }
    // Keep the derived column expressions identical to writing_message.sql.
    statement.push_str(
        "), message AS (
           INSERT INTO mash.messages(
               group_id,node_id,id,chat_id,ordinal,role,context_parent,created_at,
               content_fingerprint,analytical_nul,model_id,requested_model_id,
               dialogue_characters,has_dialogue,projection_present,origin,digest,input)
           SELECT $1,$2,id,$3,ordinal,role,context_parent,created_at,
                  content_fingerprint,analytical_nul,
                  display_tools->'model'->>'observed',display_tools->'model'->>'requested',
                  char_length(display_projection),btrim(display_projection)<>'',
                  octet_length(projection)>0,origin,digest,input
           FROM incoming
           RETURNING group_id,node_id,id
         )
         INSERT INTO mash.message_payloads(
             group_id,node_id,id,content,projection,tools,attachments,
             display_content,display_projection,display_tools,display_attachments,source)
         SELECT message.group_id,message.node_id,incoming.id,content,projection,tools,attachments,
                display_content,display_projection,display_tools,display_attachments,source
         FROM incoming JOIN message USING (id)",
    );
    statement
}
