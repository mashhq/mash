//! What the derivations read of each message of a chat, in the chat's order.
//!
//! A chat write carries these from the messages it writes, so deriving does
//! not read the chat back; a stored chat is read once for all derivations.
//! Both give the same values: a message row is kept only when its digest says
//! it was written from equal values.
use super::database;
use crate::shared::protocol::MessageRecord;
use crate::{AppError, shared::server::Identity, tools::Activity};
use sqlx::{PgConnection, types::Json};
use std::sync::Arc;

#[derive(Clone, Debug, PartialEq, Eq, sqlx::FromRow)]
pub(super) struct Input {
    pub(super) id: String,
    pub(super) ordinal: i64,
    pub(super) role: String,
    #[sqlx(try_from = "super::value::Utf8")]
    pub(super) projection: String,
    pub(super) context_parent: Option<String>,
    pub(super) created_at: Option<i64>,
    #[sqlx(try_from = "super::value::Utf8")]
    pub(super) content: String,
    pub(super) tools: Json<Activity>,
    /// Who put a user-role message into the chat: `person` or the program.
    pub(super) origin: String,
}

/// One chat's messages in order, for every derivation at once. Archive
/// import's chats are derived from what it writes; its plan test keeps this
/// statement keyed by message.
pub(super) const MESSAGES: &str = "SELECT id,ordinal,role,projection,context_parent,created_at,content,tools,origin FROM mash.message_details WHERE group_id=$1 AND node_id=$2 AND chat_id=$3 ORDER BY ordinal";

pub(super) type Inputs = Arc<[Input]>;

impl Input {
    /// The values a message's row is written with.
    pub(super) fn of(message: &MessageRecord) -> Self {
        Self {
            id: message.id.clone(),
            ordinal: message.ordinal,
            role: message.role.as_str().to_owned(),
            projection: message.projection.clone(),
            context_parent: message.context.parent().map(str::to_owned),
            created_at: message.created_at,
            content: message.content.clone(),
            tools: Json(message.tools.clone()),
            origin: message.origin.as_str().to_owned(),
        }
    }
}

/// A stored chat's inputs, read once.
pub(super) async fn read(
    connection: &mut PgConnection,
    identity: &Identity,
    chat: &str,
) -> Result<Inputs, AppError> {
    let inputs: Vec<Input> = sqlx::query_as(MESSAGES)
        .bind(&identity.group_id)
        .bind(&identity.node_id)
        .bind(chat)
        .fetch_all(connection)
        .await
        .map_err(database)?;
    Ok(inputs.into())
}

/// Carried inputs in the chat's order.
pub(super) fn ordered(mut inputs: Vec<Input>) -> Inputs {
    inputs.sort_by_key(|input| input.ordinal);
    inputs.into()
}
