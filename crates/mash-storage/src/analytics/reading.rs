use super::{AppError, Chat, Evidence, MAX_BYTES, MAX_ROWS, Memory, Message, Turn, redaction};
use rusqlite::{Connection, Row};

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
}

impl<'a> Reader<'a> {
    pub fn new(connection: &'a Connection, source: &'a str, policy: redaction::Policy) -> Self {
        Self {
            connection,
            source,
            policy,
            rows: 0,
            bytes: 0,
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
            self.rows += 1;
            self.bytes += serde_json::to_vec(&value)
                .map_err(|error| AppError::usage(error.to_string()))?
                .len();
            if self.rows > MAX_ROWS || self.bytes > MAX_BYTES {
                return Err(AppError::usage(
                    "analytics source exceeds the complete-snapshot limit; no partial results were returned",
                ));
            }
            output.push(value);
        }
        Ok(output)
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
    ) -> Result<Vec<Message>, AppError> {
        let source_id = self.source.to_owned();
        let policy = self.policy;
        let sql = match selection {
            Some(_) => super::selection::MESSAGES,
            None => {
                "SELECT id,chat_id,turn_id,ordinal,role,content,created_at,search_projection FROM messages m WHERE NOT EXISTS (SELECT 1 FROM tombstones t WHERE t.chat_id=m.chat_id) ORDER BY id"
            }
        };
        let parameters = selection
            .map(|selection| {
                serde_json::to_string(selection).map_err(|error| AppError::usage(error.to_string()))
            })
            .transpose()?;
        let bound = parameters
            .as_ref()
            .map_or_default(|value| vec![value.as_str(), source_id.as_str()]);
        self.query_parameters(sql, rusqlite::params_from_iter(bound), |row| {
            Ok(Message {
                source_id: source_id.clone(),
                id: row.get(0)?,
                chat_id: row.get(1)?,
                turn_id: row.get(2)?,
                ordinal: row.get(3)?,
                role: row.get(4)?,
                content: policy.text(&row.get::<_, String>(5)?),
                created_at: row.get(6)?,
                dialogue_text: optional_text(row, 7, policy)?,
            })
        })
    }

    pub fn turns(&mut self) -> Result<Vec<Turn>, AppError> {
        let source_id = self.source.to_owned();
        let sql = "SELECT id,chat_id,boundary,closed,created_at,updated_at FROM turns u WHERE NOT EXISTS (SELECT 1 FROM tombstones t WHERE t.chat_id=u.chat_id) ORDER BY id";
        self.query(sql, |row| {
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

    pub fn memories(&mut self) -> Result<Vec<Memory>, AppError> {
        let source_id = self.source.to_owned();
        let policy = self.policy;
        let sql = format!(
            "SELECT r.id,r.kind,r.scope,r.revision,v.body,v.recorded_at FROM {CURRENT_RECORDS} ORDER BY r.id"
        );
        self.query(&sql, |row| {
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

    pub fn evidence(&mut self) -> Result<Vec<Evidence>, AppError> {
        let source_id = self.source.to_owned();
        let policy = self.policy;
        let sql = format!(
            "SELECT e.record_id,e.revision,e.chat_id,e.message_id,e.quote FROM record_evidence e JOIN (SELECT r.id,r.revision FROM {CURRENT_RECORDS}) current ON current.id=e.record_id AND current.revision=e.revision ORDER BY e.record_id,e.position"
        );
        self.query(&sql, |row| {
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
