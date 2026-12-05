use super::{AppError, Chat, Evidence, MAX_BYTES, MAX_ROWS, Memory, Message, Turn, redaction};
use rusqlite::{Connection, Row};
mod ancestry;
mod identities;

const CURRENT_RECORDS: &str = "records r JOIN record_revisions v ON v.record_id=r.id AND v.revision=r.revision
 WHERE r.forgotten=0 AND NOT EXISTS (
 SELECT 1 FROM record_evidence e LEFT JOIN messages m ON m.id=e.message_id AND m.chat_id=e.chat_id
 WHERE e.record_id=r.id AND e.revision=r.revision AND
 (m.id IS NULL OR m.fingerprint<>e.fingerprint OR EXISTS (SELECT 1 FROM tombstones t WHERE t.chat_id=e.chat_id)))";

pub(super) struct Reader<'a> {
    connection: &'a Connection,
    source: &'a str,
    policy: redaction::Policy,
    rows: usize,
    bytes: usize,
    activity: Vec<super::tool_rows::Entry>,
}

impl<'a> Reader<'a> {
    pub fn new(connection: &'a Connection, source: &'a str, policy: redaction::Policy) -> Self {
        Self {
            connection,
            source,
            policy,
            rows: 0,
            bytes: 0,
            activity: Vec::new(),
        }
    }

    fn query<T: serde::Serialize>(
        &mut self,
        sql: &str,
        map: impl FnMut(&Row<'_>) -> rusqlite::Result<T>,
    ) -> Result<Vec<T>, AppError> {
        self.query_parameters(sql, [], map)
    }

    fn query_parameters<T: serde::Serialize>(
        &mut self,
        sql: &str,
        parameters: impl rusqlite::Params,
        map: impl FnMut(&Row<'_>) -> rusqlite::Result<T>,
    ) -> Result<Vec<T>, AppError> {
        let mut statement = self.connection.prepare(sql).map_err(AppError::database)?;
        let rows = statement
            .query_map(parameters, map)
            .map_err(AppError::database)?;
        let mut output = Vec::new();
        for row in rows {
            let value = row.map_err(AppError::database)?;
            self.account(&value)?;
            output.push(value);
        }
        Ok(output)
    }

    fn account(&mut self, value: &impl serde::Serialize) -> Result<(), AppError> {
        self.rows += 1;
        self.bytes += serde_json::to_vec(value)
            .map_err(|error| AppError::usage(error.to_string()))?
            .len();
        if self.rows > MAX_ROWS || self.bytes > MAX_BYTES {
            return Err(AppError::usage(
                "analytics source exceeds the complete-snapshot limit; no partial results were returned",
            ));
        }
        Ok(())
    }

    pub fn tool_calls(&mut self) -> Result<Vec<super::ToolCall>, AppError> {
        if self.activity.iter().all(|entry| entry.activity.is_empty()) {
            self.activity.clear();
            return Ok(Vec::new());
        }
        let tree_chats = self.tool_ancestry()?;
        let rows = super::tool_rows::rows(self.source, &self.activity, &tree_chats)?;
        for row in &rows {
            self.account(row)?;
        }
        self.activity.clear();
        Ok(rows)
    }

    pub fn chats(&mut self) -> Result<Vec<Chat>, AppError> {
        let source_id = self.source.to_owned();
        let policy = self.policy;
        let sql = "SELECT id,provider,title,project,repository,created_at,updated_at,EXISTS(SELECT 1 FROM chat_subagents s WHERE s.chat_id=c.id) FROM chats c WHERE NOT EXISTS (SELECT 1 FROM tombstones t WHERE t.chat_id=c.id) ORDER BY id";
        self.query(sql, |row| {
            Ok(Chat {
                source_id: source_id.clone(),
                id: row.get(0)?,
                agent: row.get(1)?,
                title: optional_text(row, 2, policy)?,
                project: optional_text(row, 3, policy)?,
                repository: optional_text(row, 4, policy)?,
                started_at: row.get(5)?,
                updated_at: row.get(6)?,
                is_subagent: row.get(7)?,
            })
        })
    }

    pub fn messages(
        &mut self,
        selection: Option<&super::Selection>,
        scope: Option<&super::SnapshotScope>,
        retain_tool_calls: bool,
    ) -> Result<Vec<Message>, AppError> {
        let source_id = self.source.to_owned();
        let policy = self.policy;
        let scoped_sql = super::scope::messages_sql();
        let sql = match (selection, scope) {
            (_, Some(_)) => scoped_sql.as_str(),
            (Some(_), _) => super::selection::MESSAGES,
            (None, None) => {
                "SELECT id,chat_id,turn_id,ordinal,role,content,created_at,search_projection,metadata,context_parent,(SELECT provider FROM chats WHERE id=m.chat_id) FROM messages m WHERE NOT EXISTS (SELECT 1 FROM tombstones t WHERE t.chat_id=m.chat_id) ORDER BY id"
            }
        };
        let parameters = scope
            .map(serde_json::to_string)
            .or_else(|| selection.map(serde_json::to_string))
            .transpose()
            .map_err(|error| AppError::usage(error.to_string()))?;
        let bound = parameters
            .as_ref()
            .map_or_default(|value| vec![value.as_str(), source_id.as_str()]);
        let mut entries = Vec::new();
        let mut activity_bytes = 0;
        let messages = self.query_parameters(sql, rusqlite::params_from_iter(bound), |row| {
            let raw_content: String = row.get(5)?;
            let metadata: Option<String> = row.get(8)?;
            let mut activity =
                crate::tools::Activity::decode(metadata.as_deref()).map_err(|error| {
                    rusqlite::Error::FromSqlConversionFailure(
                        8,
                        rusqlite::types::Type::Text,
                        Box::new(std::io::Error::other(error.error.message)),
                    )
                })?;
            let provider: crate::provider::Provider = row.get(10)?;
            let kind = if retain_tool_calls
                && selection.is_none()
                && provider == crate::provider::Provider::Codex
                && !activity.is_empty()
            {
                mash_silver::codex_store::items::restore_execution(&raw_content, &mut activity)
                    .map(str::to_owned)
            } else {
                None
            };
            activity.validate().map_err(|error| {
                rusqlite::Error::FromSqlConversionFailure(
                    8,
                    rusqlite::types::Type::Text,
                    Box::new(std::io::Error::other(error.error.message)),
                )
            })?;
            activity.map_strings(|text| policy.text(text));
            let message = Message {
                source_id: source_id.clone(),
                id: row.get(0)?,
                chat_id: row.get(1)?,
                turn_id: row.get(2)?,
                ordinal: row.get(3)?,
                role: row.get(4)?,
                content: policy.text(&raw_content),
                created_at: row.get(6)?,
                dialogue_text: optional_text(row, 7, policy)?,
                model_id: activity
                    .model
                    .as_ref()
                    .and_then(|model| model.observed.clone()),
                requested_model_id: activity
                    .model
                    .as_ref()
                    .and_then(|model| model.requested.clone()),
            };
            if retain_tool_calls && selection.is_none() {
                for call in &mut activity.tool_calls {
                    call.input = None;
                }
                activity.model = None;
                activity_bytes += activity.retained_size();
                if activity_bytes > MAX_BYTES {
                    return Err(rusqlite::Error::FromSqlConversionFailure(
                        8,
                        rusqlite::types::Type::Text,
                        Box::new(std::io::Error::other(
                            "analytics activity exceeds its complete-snapshot limit",
                        )),
                    ));
                }
                entries.push(super::tool_rows::Entry {
                    id: message.id.clone(),
                    chat_id: message.chat_id.clone(),
                    turn_id: message.turn_id.clone(),
                    ordinal: message.ordinal,
                    parent: row.get(9)?,
                    activity,
                    kind,
                });
            }
            Ok(message)
        })?;
        self.activity = entries;
        Ok(messages)
    }

    pub fn excluded_undated(&self, scope: Option<&super::SnapshotScope>) -> Result<u64, AppError> {
        let Some(scope) = scope.filter(|scope| scope.start.is_some() || scope.end.is_some()) else {
            return Ok(0);
        };
        let scope =
            serde_json::to_string(scope).map_err(|error| AppError::usage(error.to_string()))?;
        self.connection.query_row(
            "SELECT count(*) FROM json_each(?1,'$.chats') selected CROSS JOIN messages m
             ON m.chat_id=selected.value->>'$.chat_id'
             WHERE m.created_at IS NULL
             AND NOT EXISTS (SELECT 1 FROM tombstones t WHERE t.chat_id=m.chat_id)
             AND (json_extract(?1,'$.turns') IS NULL OR (m.chat_id,m.turn_id) IN
             (SELECT value->>'$.chat_id',value->>'$.turn_id' FROM json_each(?1,'$.turns') WHERE value->>'$.source_id'=?2))",
            [&scope, self.source], |row| row.get::<_, u32>(0),
        ).map(u64::from).map_err(AppError::database)
    }

    pub fn turns(&mut self, ids: Option<&str>) -> Result<Vec<Turn>, AppError> {
        let source_id = self.source.to_owned();
        let sql = "SELECT id,chat_id,boundary,closed,created_at,updated_at FROM turns u WHERE NOT EXISTS (SELECT 1 FROM tombstones t WHERE t.chat_id=u.chat_id) AND (?1 IS NULL OR u.id IN (SELECT value FROM json_each(?1))) ORDER BY id";
        self.query_parameters(sql, [ids], |row| {
            Ok(Turn {
                source_id: source_id.clone(),
                id: row.get(0)?,
                chat_id: row.get(1)?,
                boundary: vocabulary(row, 2)?,
                closed: row.get(3)?,
                created_at: row.get(4)?,
                updated_at: row.get(5)?,
            })
        })
    }

    pub fn memories(&mut self, messages: Option<&str>) -> Result<Vec<Memory>, AppError> {
        let source_id = self.source.to_owned();
        let policy = self.policy;
        let sql = format!(
            "SELECT r.id,r.kind,r.scope,r.revision,v.body,v.recorded_at FROM {CURRENT_RECORDS}
             AND (?1 IS NULL OR EXISTS (SELECT 1 FROM record_evidence selected WHERE selected.record_id=r.id AND selected.revision=r.revision AND selected.message_id IN (SELECT value FROM json_each(?1)))) ORDER BY r.id"
        );
        self.query_parameters(&sql, [messages], |row| {
            let body: crate::records::Body = serde_json::from_str(&row.get::<_, String>(4)?)
                .map_err(|error| {
                    rusqlite::Error::FromSqlConversionFailure(
                        4,
                        rusqlite::types::Type::Text,
                        Box::new(error),
                    )
                })?;
            Ok(Memory {
                source_id: source_id.clone(),
                id: row.get(0)?,
                kind: vocabulary(row, 1)?,
                scope: policy.text(&row.get::<_, String>(2)?),
                revision: row.get(3)?,
                body: policy.text(&body.statement),
                recorded_at: row.get(5)?,
            })
        })
    }

    pub fn evidence(&mut self, messages: Option<&str>) -> Result<Vec<Evidence>, AppError> {
        let source_id = self.source.to_owned();
        let policy = self.policy;
        let sql = format!(
            "SELECT e.record_id,e.revision,e.chat_id,e.message_id,e.quote FROM record_evidence e JOIN (SELECT r.id,r.revision FROM {CURRENT_RECORDS}) current ON current.id=e.record_id AND current.revision=e.revision WHERE (?1 IS NULL OR e.message_id IN (SELECT value FROM json_each(?1))) ORDER BY e.record_id,e.position"
        );
        self.query_parameters(&sql, [messages], |row| {
            Ok(Evidence {
                source_id: source_id.clone(),
                record_id: row.get(0)?,
                revision: row.get(1)?,
                chat_id: row.get(2)?,
                message_id: row.get(3)?,
                quote: policy.text(&row.get::<_, String>(4)?),
            })
        })
    }
}

fn vocabulary<T: serde::de::DeserializeOwned>(row: &Row<'_>, index: usize) -> rusqlite::Result<T> {
    let value: String = row.get(index)?;
    T::deserialize(serde::de::value::StrDeserializer::<serde::de::value::Error>::new(&value))
        .map_err(|error| {
            rusqlite::Error::FromSqlConversionFailure(
                index,
                rusqlite::types::Type::Text,
                Box::new(error),
            )
        })
}

fn optional_text(
    row: &Row<'_>,
    index: usize,
    policy: redaction::Policy,
) -> rusqlite::Result<Option<String>> {
    Ok(row
        .get::<_, Option<String>>(index)?
        .map(|value| policy.text(&value)))
}
