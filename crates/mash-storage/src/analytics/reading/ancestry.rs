//! Read only canonical ancestry headers omitted by a scoped message selection.
use super::Reader;
use crate::{AppError, analytics::tool_rows::Entry};
use std::collections::HashSet;

#[derive(serde::Serialize)]
struct Header {
    id: String,
    chat_id: String,
    ordinal: i64,
    parent: Option<String>,
}

impl Reader<'_> {
    pub(super) fn tool_ancestry(&mut self) -> Result<HashSet<String>, AppError> {
        let chats: HashSet<_> = self
            .activity
            .iter()
            .filter(|entry| !entry.activity.is_empty())
            .map(|entry| entry.chat_id.as_str())
            .collect();
        let encoded =
            serde_json::to_string(&chats).map_err(|error| AppError::usage(error.to_string()))?;
        let tree_chats = self.query_parameters(
            "SELECT DISTINCT chat_id FROM messages WHERE chat_id IN (SELECT value FROM json_each(?1)) AND context_parent IS NOT NULL",
            [&encoded], |row| row.get::<_, String>(0),
        )?.into_iter().collect();
        let ids: HashSet<_> = self.activity.iter().map(|entry| entry.id.clone()).collect();
        let missing: HashSet<_> = self
            .activity
            .iter()
            .filter_map(|entry| entry.parent.as_deref())
            .filter(|parent| !parent.is_empty() && !ids.contains(*parent))
            .collect();
        if missing.is_empty() {
            return Ok(tree_chats);
        }
        let encoded =
            serde_json::to_string(&missing).map_err(|error| AppError::usage(error.to_string()))?;
        let headers = self.query_parameters(
            "WITH RECURSIVE ancestors(id,chat_id,ordinal,context_parent) AS (
                SELECT id,chat_id,ordinal,context_parent FROM messages WHERE id IN (SELECT value FROM json_each(?1))
                UNION SELECT m.id,m.chat_id,m.ordinal,m.context_parent FROM messages m JOIN ancestors a ON m.id=a.context_parent
            ) SELECT id,chat_id,ordinal,context_parent FROM ancestors ORDER BY id",
            [&encoded], |row| Ok(Header { id: row.get(0)?, chat_id: row.get(1)?, ordinal: row.get(2)?, parent: row.get(3)? }),
        )?;
        self.activity.extend(
            headers
                .into_iter()
                .filter(|header| !ids.contains(&header.id))
                .map(|header| Entry {
                    id: header.id,
                    chat_id: header.chat_id,
                    ordinal: header.ordinal,
                    parent: header.parent,
                    turn_id: None,
                    activity: crate::tools::Activity::default(),
                    kind: None,
                }),
        );
        Ok(tree_chats)
    }
}
