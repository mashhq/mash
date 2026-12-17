//! Counts for questions about tendencies: stored claims counted by
//! what they are about, with a few cited examples of each of the largest
//! groups, and references counted by what they name. Read-only SELECTs
//! run through the service's checks and retain their numerical results.
use super::context::Context as Run;
use super::lookups::{Found, blank, number, text};
use super::statements_search;
use super::types::Facet;
use super::types::Item;
use crate::AppError;
use std::collections::BTreeMap;

/// Groups counted, and cited examples kept of each.
const GROUPS: u32 = 25;
const EXAMPLES: usize = 5;

pub(crate) async fn facts(
    run: &mut Run<'_>,
    facet: Facet,
    value: Option<&str>,
    words: &[String],
) -> Result<Found, AppError> {
    let (sql, parameters) = statements_search::tally(facet, value, words);
    let scope = run.scope.clone();
    let counted = run.query(sql, parameters, Some(scope), GROUPS).await?;
    let mut found = super::lookups::found(&counted);
    let mut kept: BTreeMap<String, usize> = BTreeMap::new();
    let mut spellings: BTreeMap<String, String> = BTreeMap::new();
    for row in &counted.rows {
        let (Some(about), Some(chats)) =
            (text(&counted, row, "about"), number(&counted, row, "chats"))
        else {
            continue;
        };
        let figure = run.figure(
            &format!("chats with {} {about}", facet.name()),
            chats,
            "chats",
        );
        found.figures.push(figure);
        // Examples are found by their own spelling, counted under the
        // merged name.
        for spelling in text(&counted, row, "spellings")
            .unwrap_or_default()
            .split(" | ")
            .filter(|spelling| !spelling.is_empty())
        {
            spellings.insert(spelling.to_owned(), about.clone());
        }
        kept.insert(about, 0);
    }
    // Cited examples of the largest groups, so a reader can check them.
    let examples = super::lookups::facts(run, facet, value, words, None).await?;
    found.truncated |= counted.truncated;
    for item in examples.items {
        let about = item
            .text
            .split_once(": ")
            .map_or_else(
                || item.value.clone().unwrap_or_default(),
                |(subject, _)| subject.to_owned(),
            )
            .to_lowercase();
        let about = spellings.get(&about).cloned().unwrap_or(about);
        if let Some(count) = kept.get_mut(&about)
            && *count < EXAMPLES
        {
            *count += 1;
            found.items.push(item);
        }
    }
    Ok(found)
}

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
