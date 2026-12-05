use super::{SCOPE, SELECTED, TOOLS};
use crate::{AppError, history::database};
use futures_util::TryStreamExt;
use serde::{Serialize, de::DeserializeOwned};
use sqlx::{AssertSqlSafe, PgConnection, Row, types::Json};

const MAX_BYTES: usize = 256 * 1024 * 1024 - 1024;
const MAX_ROWS: usize = 2_000_000;

pub(super) struct Reader<'a> {
    group: &'a str,
    context: &'a serde_json::Value,
    bytes: usize,
    rows: usize,
}

impl<'a> Reader<'a> {
    pub(super) const fn new(group: &'a str, context: &'a serde_json::Value) -> Self {
        Self {
            group,
            context,
            bytes: 0,
            rows: 0,
        }
    }

    pub(super) async fn read<T: DeserializeOwned>(
        &mut self,
        connection: &mut PgConnection,
        selection: &str,
    ) -> Result<Vec<T>, AppError> {
        // The selections are fixed service SQL. Clients supply only bound JSON.
        let sql = format!(
            "{SCOPE}{TOOLS}{SELECTED} SELECT CASE WHEN octet_length(row_to_json(result)::text)<={MAX_BYTES}
            THEN row_to_json(result)::text END FROM ({selection}) result LIMIT {}",
            MAX_ROWS + 1
        );
        let mut stream = sqlx::query(AssertSqlSafe(sql))
            .bind(self.group)
            .bind(Json(self.context))
            .fetch(connection);
        let mut result = Vec::new();
        while let Some(row) = stream.try_next().await.map_err(database)? {
            let text: Option<String> = row.try_get(0).map_err(database)?;
            let text = text.ok_or_else(limit)?;
            self.bytes += text.len();
            self.rows += 1;
            if self.bytes > MAX_BYTES || self.rows > MAX_ROWS {
                return Err(limit());
            }
            result.push(
                serde_json::from_str(&text)
                    .map_err(|_| AppError::database_data("invalid canonical analytical row"))?,
            );
        }
        Ok(result)
    }

    pub(super) fn validate_output(value: &impl Serialize) -> Result<(), AppError> {
        let bytes = serde_json::to_vec(value)
            .map_err(|_| AppError::internal("analytical selection could not be encoded"))?;
        if bytes.len() > MAX_BYTES {
            return Err(limit());
        }
        Ok(())
    }
}

fn limit() -> AppError {
    AppError::usage(
        "analytical selection exceeds its complete-result limit; select fewer chats or a shorter period",
    )
}
