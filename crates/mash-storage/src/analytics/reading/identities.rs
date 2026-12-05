use super::super::{AppError, SnapshotScope};
use super::Reader;
use serde::Serialize;

#[derive(Serialize)]
pub(in super::super) struct Identity {
    pub id: String,
    pub chat_id: String,
    pub turn_id: Option<String>,
}

impl Reader<'_> {
    /// The scope predicate is shared with the full reader, but packed bodies and
    /// tool metadata never cross the SQLite boundary for these identity reads.
    pub(in super::super) fn identities(
        &mut self,
        scope: &SnapshotScope,
    ) -> Result<Vec<Identity>, AppError> {
        let scope =
            serde_json::to_string(scope).map_err(|error| AppError::usage(error.to_string()))?;
        let sql = format!(
            "SELECT m.id,m.chat_id,m.turn_id {}",
            super::super::scope::MESSAGE_SCOPE
        );
        self.query_parameters(&sql, [&scope, self.source], |row| {
            Ok(Identity {
                id: row.get(0)?,
                chat_id: row.get(1)?,
                turn_id: row.get(2)?,
            })
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn analytics_planned_identity_reads_obey_shared_row_and_byte_limits() {
        use super::super::super::{ChatRef, MAX_BYTES, MAX_ROWS, redaction};
        let (_directory, _path, connection) = super::super::super::tests::fixture();
        let scope = SnapshotScope {
            chats: Some(vec![ChatRef {
                source_id: "source".into(),
                chat_id: "chat".into(),
            }]),
            ..Default::default()
        };
        let mut reader = Reader::new(&connection, "source", redaction::Policy::ON);
        reader.rows = MAX_ROWS;
        assert!(reader.identities(&scope).is_err());
        reader.rows = 0;
        reader.bytes = MAX_BYTES;
        assert!(reader.identities(&scope).is_err());
    }
}
