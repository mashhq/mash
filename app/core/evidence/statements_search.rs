//! Fixed statements for counting stored references. Every value is bound.
use super::statements::{Statement, matching};
use crate::analytics::Scalar;
use std::collections::BTreeMap;

/// References counted by what they name, largest first.
pub(crate) fn references(reference: Option<&str>, words: &[String]) -> Statement {
    let mut parameters = BTreeMap::new();
    let mut sql = String::from(
        "SELECT kind, key, count(DISTINCT source_id || ':' || chat_id) AS chats, \
         count(*) AS mentions, min(message_id) AS message_id, min(chat_id) AS chat_id, \
         min(source_id) AS source_id FROM references WHERE TRUE",
    );
    if let Some(reference) = reference {
        sql.push_str(" AND kind = $reference");
        parameters.insert("reference".into(), Scalar::Text(reference.to_lowercase()));
    }
    matching(&mut sql, &mut parameters, "key", words);
    sql.push_str(" GROUP BY kind, key ORDER BY chats DESC, mentions DESC, key");
    (sql, parameters)
}

#[cfg(test)]
pub(crate) fn all() -> Vec<Statement> {
    let words = vec!["release".to_owned()];
    vec![references(Some("file"), &words), references(None, &[])]
}
