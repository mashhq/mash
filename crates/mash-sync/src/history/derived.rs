//! Write a chat's derived rows by difference against what is stored.
//!
//! Each row is written with a digest of the values it was written from and
//! of the statement that wrote it, and rows are compared by identifier and
//! digest alone: reading back a long chat's rows whole cost more than the
//! rest of deriving it. An equal digest keeps the row; any other difference,
//! including one only in how a value is spelled, a row written before rows
//! had digests, or a change to the statement, deletes the stored row and
//! inserts the derived one, so the result always equals deleting them all
//! and inserting what was derived. Both statements go by identifier and
//! never join the derived set, whose size PostgreSQL cannot estimate.
use super::database;
use crate::{AppError, shared::server::Identity};
use serde_json::Value;
use sqlx::{PgConnection, types::Json};
use std::collections::HashMap;

/// A table of rows derived from one chat, each with an `id` and a `chat_id`.
#[derive(Clone, Copy)]
pub(super) enum Table {
    Turns,
    ToolActivity,
    Sessions,
    Spans,
}

impl Table {
    fn select(self) -> &'static str {
        match self {
            Self::Turns => {
                "SELECT id,digest FROM mash.turns WHERE group_id=$1 AND node_id=$2 AND chat_id=$3"
            }
            Self::ToolActivity => {
                "SELECT id,digest FROM mash.tool_activity WHERE group_id=$1 AND node_id=$2 AND chat_id=$3"
            }
            Self::Sessions => {
                "SELECT id,digest FROM mash.chat_sessions WHERE group_id=$1 AND node_id=$2 AND chat_id=$3"
            }
            Self::Spans => {
                "SELECT id,digest FROM mash.chat_activity_spans WHERE group_id=$1 AND node_id=$2 AND chat_id=$3"
            }
        }
    }

    fn delete(self) -> &'static str {
        match self {
            Self::Turns => {
                "DELETE FROM mash.turns WHERE group_id=$1 AND node_id=$2 AND chat_id=$3 AND id=ANY($4)"
            }
            Self::ToolActivity => {
                "DELETE FROM mash.tool_activity WHERE group_id=$1 AND node_id=$2 AND chat_id=$3 AND id=ANY($4)"
            }
            Self::Sessions => {
                "DELETE FROM mash.chat_sessions WHERE group_id=$1 AND node_id=$2 AND chat_id=$3 AND id=ANY($4)"
            }
            Self::Spans => {
                "DELETE FROM mash.chat_activity_spans WHERE group_id=$1 AND node_id=$2 AND chat_id=$3 AND id=ANY($4)"
            }
        }
    }

    fn insert(self) -> &'static str {
        match self {
            Self::Turns => {
                "INSERT INTO mash.turns(group_id,node_id,id,chat_id,revision,boundary,closed,created_at,updated_at,digest) SELECT $1,$2,w.id,w.chat_id,w.revision,w.boundary,w.closed,w.created_at,w.updated_at,w.digest FROM jsonb_to_recordset($3) w(id text,chat_id text,revision text,boundary text,closed boolean,created_at bigint,updated_at bigint,digest text)"
            }
            Self::ToolActivity => {
                "INSERT INTO mash.tool_activity(group_id,node_id,id,chat_id,turn_id,call_id,tool_name,tool_kind,call_message_id,result_message_id,status,duration_ms,started_at,completed_at,duration_source,duration_message_id,pairing_status,duration_status,call_execution,result_execution,call_created_at,call_turn_id,result_created_at,result_turn_id,program,program_status,exit_status,digest) SELECT $1,$2,w.* FROM jsonb_to_recordset($3) w(id text,chat_id text,turn_id text,call_id text,tool_name text,tool_kind text,call_message_id text,result_message_id text,status text,duration_ms numeric,started_at bigint,completed_at bigint,duration_source text,duration_message_id text,pairing_status text,duration_status text,call_execution jsonb,result_execution jsonb,call_created_at bigint,call_turn_id text,result_created_at bigint,result_turn_id text,program text,program_status text,exit_status integer,digest text)"
            }
            Self::Sessions => {
                "INSERT INTO mash.chat_sessions(group_id,node_id,id,chat_id,ordinal,started_at,ended_at,active_ms,busy_ms,messages,turns,tool_calls,digest) SELECT $1,$2,w.* FROM jsonb_to_recordset($3) w(id text,chat_id text,ordinal bigint,started_at bigint,ended_at bigint,active_ms bigint,busy_ms bigint,messages bigint,turns bigint,tool_calls bigint,digest text)"
            }
            Self::Spans => {
                "INSERT INTO mash.chat_activity_spans(group_id,node_id,id,chat_id,kind,started_at,ended_at,items,digest) SELECT $1,$2,w.* FROM jsonb_to_recordset($3) w(id text,chat_id text,kind text,started_at bigint,ended_at bigint,items bigint,digest text)"
            }
        }
    }
}

/// Make the chat's rows in `table` equal `wanted`, each a JSON object of
/// every column but the machine's, writing only the rows that differ.
pub(super) async fn write(
    connection: &mut PgConnection,
    identity: &Identity,
    table: Table,
    chat: &str,
    wanted: Vec<Value>,
) -> Result<(), AppError> {
    difference(connection, identity, table, chat, wanted, Rows::All).await
}

/// Which of the chat's stored rows a write compares against.
#[derive(Clone, Copy, PartialEq)]
enum Rows {
    /// All of them: rows absent from the wanted set are deleted.
    All,
    /// Only those with the wanted identifiers; the others stay.
    Wanted,
}

async fn difference(
    connection: &mut PgConnection,
    identity: &Identity,
    table: Table,
    chat: &str,
    wanted: Vec<Value>,
    rows: Rows,
) -> Result<(), AppError> {
    let stored: Vec<(String, Option<String>)> = if rows == Rows::Wanted {
        let ids: Vec<String> = wanted.iter().map(id).collect();
        sqlx::query_as(sqlx::AssertSqlSafe(format!(
            "{} AND id=ANY($4)",
            table.select()
        )))
        .bind(&identity.group_id)
        .bind(&identity.node_id)
        .bind(chat)
        .bind(ids)
        .fetch_all(&mut *connection)
        .await
    } else {
        sqlx::query_as(table.select())
            .bind(&identity.group_id)
            .bind(&identity.node_id)
            .bind(chat)
            .fetch_all(&mut *connection)
            .await
    }
    .map_err(database)?;
    let mut stored: HashMap<String, Option<String>> = stored.into_iter().collect();
    let mut stale = Vec::new();
    let mut missing = Vec::new();
    for mut row in wanted {
        let digest = digest(table, &row)?;
        let id = id(&row);
        match stored.remove(&id) {
            Some(Some(kept)) if kept == digest => {}
            Some(_) => {
                stale.push(id);
                missing.push(row_with(&mut row, digest));
            }
            None => missing.push(row_with(&mut row, digest)),
        }
    }
    stale.extend(stored.into_keys());
    if !stale.is_empty() {
        sqlx::query(table.delete())
            .bind(&identity.group_id)
            .bind(&identity.node_id)
            .bind(chat)
            .bind(&stale)
            .execute(&mut *connection)
            .await
            .map_err(database)?;
    }
    if !missing.is_empty() {
        sqlx::query(table.insert())
            .bind(&identity.group_id)
            .bind(&identity.node_id)
            .bind(Json(&missing))
            .execute(&mut *connection)
            .await
            .map_err(database)?;
    }
    Ok(())
}

/// BLAKE3 of the statement that writes the row and of the row's values.
fn digest(table: Table, row: &Value) -> Result<String, AppError> {
    let values = serde_json::to_vec(row)
        .map_err(|_| AppError::internal("could not encode a derived row"))?;
    let mut hasher = blake3::Hasher::new();
    hasher.update(table.insert().as_bytes());
    hasher.update(&values);
    Ok(hasher.finalize().to_hex().to_string())
}

fn row_with(row: &mut Value, digest: String) -> Value {
    if let Value::Object(fields) = row {
        fields.insert("digest".into(), Value::String(digest));
    }
    std::mem::take(row)
}

pub(super) fn id(row: &Value) -> String {
    row.get("id")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_owned()
}

/// Make the stored rows with the identifiers of `wanted` equal it, leaving
/// the chat's other rows alone: one bounded step of a long chat's
/// background derivation. [`delete_absent`] ends it.
pub(super) async fn write_part(
    connection: &mut PgConnection,
    identity: &Identity,
    table: Table,
    chat: &str,
    wanted: Vec<Value>,
) -> Result<(), AppError> {
    difference(connection, identity, table, chat, wanted, Rows::Wanted).await
}

/// Delete the chat's rows in `table` whose identifiers `wanted` lacks.
pub(super) async fn delete_absent(
    connection: &mut PgConnection,
    identity: &Identity,
    table: Table,
    chat: &str,
    wanted: &[String],
) -> Result<(), AppError> {
    sqlx::query(sqlx::AssertSqlSafe(format!(
        "{} AND NOT id=ANY($4)",
        table.delete().trim_end_matches(" AND id=ANY($4)")
    )))
    .bind(&identity.group_id)
    .bind(&identity.node_id)
    .bind(chat)
    .bind(wanted)
    .execute(connection)
    .await
    .map_err(database)?;
    Ok(())
}
