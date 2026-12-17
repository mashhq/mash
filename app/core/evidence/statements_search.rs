//! Fixed statements for counting stored claims and references. Every value is bound.
use super::statements::{SAID, Statement, matching};
use super::types::Facet;
use crate::analytics::Scalar;
use std::collections::BTreeMap;

/// The name a claim is counted under where the history has merged it: a
/// choice's canonical subject, or the base topic a topic phrase was placed
/// in, by the chat's own spelling.
const MERGED: &str = "coalesce(\
     (SELECT m.subject FROM subject_mentions m WHERE f.facet = 'choice' \
      AND m.source_id = f.source_id AND m.chat_id = f.chat_id AND m.variant = f.subject \
      AND m.subject IS NOT NULL LIMIT 1), \
     (SELECT t.title FROM topic_phrases p JOIN topics t ON t.topic_id = p.topic_id \
      WHERE f.facet = 'topic' AND p.source_id = f.source_id AND p.chat_id = f.chat_id \
      AND p.phrase = f.subject AND t.title IS NOT NULL LIMIT 1))";

/// Claims counted by what they are about, largest first: a choice's
/// canonical subject or a topic phrase's topic where the history has merged
/// its spellings, else its subject, else the goal category or outcome; with
/// the spellings counted under each.
pub(crate) fn tally(facet: Facet, value: Option<&str>, words: &[String]) -> Statement {
    let mut parameters = BTreeMap::from([("facet".into(), Scalar::Text(facet.name().into()))]);
    let mut sql = format!(
        "SELECT about, count(DISTINCT source_id || ':' || chat_id) AS chats, count(*) AS claims, \
         string_agg(DISTINCT spelling, ' | ') AS spellings FROM \
         (SELECT f.source_id, f.chat_id, lower(coalesce(f.subject, f.value)) AS spelling, \
         lower(coalesce({MERGED}, f.subject, f.value)) AS about \
         FROM annotation_facts f WHERE latest AND state IN ('current', 'stale') AND facet = $facet \
         AND coalesce(subject, value) IS NOT NULL"
    );
    if let Some(value) = value {
        sql.push_str(" AND lower(value) = $value");
        parameters.insert("value".into(), Scalar::Text(value.to_lowercase()));
    }
    matching(&mut sql, &mut parameters, SAID, words);
    sql.push_str(") AS said GROUP BY about ORDER BY chats DESC, claims DESC, about");
    (sql, parameters)
}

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
    vec![
        tally(Facet::Choice, Some("technology"), &words),
        tally(Facet::Friction, None, &[]),
        tally(Facet::Topic, None, &words),
        references(Some("file"), &words),
        references(None, &[]),
    ]
}
