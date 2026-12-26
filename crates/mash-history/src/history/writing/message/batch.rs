//! Bounded inserts for a chat that has no stored message rows.
use super::{Json, JsonText, Row, database};
use crate::{AppError, shared::server::Identity};
use sqlx::{Arguments, AssertSqlSafe, PgConnection, postgres::PgArguments};
use std::collections::HashMap;
use tracing::Instrument as _;

#[cfg(test)]
mod width_bench;

pub(in crate::history::writing) const MAX_ROWS: usize = 128;
const TARGET_BYTES: usize = 2 * 1024 * 1024;
const ROW_PARAMETERS: usize = 21;
const SCOPE_PARAMETERS: usize = 3;

#[derive(Default)]
pub(in crate::history::writing) struct Batch {
    arguments: PgArguments,
    ids: Vec<String>,
    bytes: usize,
    #[cfg(test)]
    limits: Option<(usize, usize)>,
}

impl Batch {
    pub(in crate::history::writing) fn holds_whole_chat(&self, messages: usize) -> bool {
        messages > 0 && self.ids.len() == messages
    }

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
        if self.ids.len() == max_rows || self.bytes.saturating_add(size) > target_bytes {
            Box::pin(self.flush(connection)).await?;
        }
        if size > target_bytes {
            return Box::pin(row.insert(connection, identity, &digest, input)).await;
        }
        if self.ids.is_empty() {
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
        add(arguments, row.projection.map(str::as_bytes))?;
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
        add(arguments, row.dialogue_characters)?;
        add(arguments, row.has_dialogue)?;
        self.ids.push(row.id.to_owned());
        self.bytes += size;
        Ok(())
    }

    pub(in crate::history::writing) async fn flush(
        &mut self,
        connection: &mut PgConnection,
    ) -> Result<(), AppError> {
        self.flush_rows(connection, None).await
    }

    pub(in crate::history::writing) async fn flush_with_turns(
        &mut self,
        connection: &mut PgConnection,
        members: &HashMap<String, String>,
    ) -> Result<(), AppError> {
        self.flush_rows(connection, Some(members)).await
    }

    async fn flush_rows(
        &mut self,
        connection: &mut PgConnection,
        members: Option<&HashMap<String, String>>,
    ) -> Result<(), AppError> {
        if self.ids.is_empty() {
            return Ok(());
        }
        let mut pending = std::mem::take(self);
        #[cfg(test)]
        {
            self.limits = pending.limits;
        }
        if let Some(members) = members {
            let turns: Vec<_> = pending
                .ids
                .iter()
                .map(|id| members.get(id).map(String::as_str))
                .collect();
            add(&mut pending.arguments, &turns[..])?;
        }
        let rows = pending.ids.len();
        sqlx::query_with(
            AssertSqlSafe(statement(rows, members.is_some())),
            pending.arguments,
        )
        .persistent(self.limits().0 == rows)
        .execute(connection)
        .instrument(tracing::info_span!(
            "history_insert_message_batch",
            messages = rows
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

fn statement(rows: usize, turns: bool) -> String {
    let mut statement = String::from(
        "WITH incoming(id,ordinal,role,context_parent,content,projection,created_at,tools,attachments,
                       display_content,display_projection,display_tools,display_attachments,
                       content_fingerprint,analytical_nul,origin,digest,input,source,
                       dialogue_characters,has_dialogue,batch_position) AS (VALUES ",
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
        statement.push(',');
        statement.push_str(&(row + 1).to_string());
        statement.push(')');
    }
    let turn = if turns {
        format!("(${}::text[])[batch_position]", parameter + 1)
    } else {
        String::from("NULL")
    };
    // Keep the derived column expressions identical to writing_message.sql.
    statement.push_str(
        "), message AS (
           INSERT INTO mash.messages(
               group_id,node_id,id,chat_id,ordinal,role,context_parent,created_at,
               content_fingerprint,analytical_nul,model_id,requested_model_id,
               dialogue_characters,has_dialogue,projection_present,origin,digest,input,turn_id)
           SELECT $1,$2,id,$3,ordinal,role,context_parent,created_at,
                  content_fingerprint,analytical_nul,
                  display_tools->'model'->>'observed',display_tools->'model'->>'requested',
                  dialogue_characters,has_dialogue,
                  octet_length(coalesce(projection,content))>0,origin,digest,input,",
    );
    statement.push_str(&turn);
    statement.push_str(
        " FROM incoming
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
