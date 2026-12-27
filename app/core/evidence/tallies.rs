//! Counts for questions about tendencies: references counted by what
//! they name. Read-only SELECTs run through the service's checks and
//! retain their numerical results.
use super::context::Context as Run;
use super::lookups::{Found, blank, number, text};
use super::statements_search;
use super::types::Item;
use crate::AppError;

/// Groups counted, and cited examples kept of each.
const GROUPS: u32 = 25;

pub(crate) async fn references(
    run: &mut Run<'_>,
    reference: Option<&str>,
    words: &[String],
) -> Result<Found, AppError> {
    let (sql, parameters) = statements_search::references(reference, words);
    let scope = run.scope.clone();
    let counted = run.query(sql, parameters, Some(scope), GROUPS).await?;
    let mut found = super::lookups::found(&counted);
    for row in &counted.rows {
        let field = |name: &str| text(&counted, row, name);
        let (Some(kind), Some(key), Some(chats)) =
            (field("kind"), field("key"), number(&counted, row, "chats"))
        else {
            continue;
        };
        let figure = run.figure(&format!("chats naming {kind} {key}"), chats, "chats");
        found.figures.push(figure);
        let item = run.item(Item {
            kind: "reference".into(),
            value: Some(kind),
            text: key,
            source_id: field("source_id").unwrap_or_default(),
            chat_id: field("chat_id"),
            message_id: field("message_id"),
            ..blank()
        });
        found.items.push(item);
    }
    Ok(found)
}
