//! The fixed statements for counting claims and references, and for the
//! budgeted chapter search: which chapters stored notes and facts point
//! at, each chapter's notes for the relevance test, and a chapter's
//! dialogue by its message range. Every value is bound.
use super::plan::Facet;
use super::statements::{SAID, Statement, matching};
use crate::analytics::Scalar;
use std::collections::BTreeMap;
use std::fmt::Write as _;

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
pub(super) fn tally(facet: Facet, value: Option<&str>, words: &[String]) -> Statement {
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
pub(super) fn references(reference: Option<&str>, words: &[String]) -> Statement {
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

/// Chapters whose notes hold the words or are of the kinds asked, with how
/// many of their items do; the seeds stored notes give a chapter search.
pub(super) fn noted_chapters(kinds: &[&str], words: &[String]) -> Statement {
    let mut parameters = BTreeMap::new();
    let mut sql = String::from(
        "SELECT source_id, chat_id, chapter, last_ordinal, messages, count(*) AS hits, \
         min(node) AS node FROM chapter_notes WHERE status = 'ok' AND item IS NOT NULL",
    );
    if !kinds.is_empty() {
        let tests: Vec<String> = kinds
            .iter()
            .enumerate()
            .map(|(index, kind)| {
                parameters.insert(format!("kind{index}"), Scalar::Text((*kind).into()));
                format!("kind = $kind{index}")
            })
            .collect();
        let _ = write!(sql, " AND ({})", tests.join(" OR "));
    }
    matching(&mut sql, &mut parameters, SAID, words);
    sql.push_str(
        " GROUP BY source_id, chat_id, chapter, last_ordinal, messages \
         ORDER BY hits DESC, source_id, chat_id, last_ordinal",
    );
    (sql, parameters)
}

/// The messages stored claims of these facets cite, with their place in
/// their chat; a chat-level claim seeds the chapter it cites.
pub(super) fn cited_places(facets: &[Facet], words: &[String]) -> Statement {
    let mut parameters = BTreeMap::new();
    let mut sql = String::from(
        "SELECT f.source_id, f.chat_id, m.ordinal, f.node FROM annotation_facts f \
         JOIN messages m ON m.source_id = f.source_id AND m.id = f.message_id \
         WHERE f.latest AND f.state IN ('current', 'stale')",
    );
    if !facets.is_empty() {
        let tests: Vec<String> = facets
            .iter()
            .enumerate()
            .map(|(index, facet)| {
                parameters.insert(format!("facet{index}"), Scalar::Text(facet.name().into()));
                format!("f.facet = $facet{index}")
            })
            .collect();
        let _ = write!(sql, " AND ({})", tests.join(" OR "));
    }
    matching(
        &mut sql,
        &mut parameters,
        "coalesce(f.subject, '') || ' ' || coalesce(f.statement, '') || ' ' || coalesce(f.quote, '')",
        words,
    );
    sql.push_str(" ORDER BY f.written_at DESC, f.source_id, f.chat_id");
    (sql, parameters)
}

/// The chapter notes of the selected chats, in order, for the relevance
/// test: a few hundred characters judged instead of the dialogue.
pub(super) const CHAPTER_NOTES: &str = "SELECT source_id, chat_id, chapter, last_ordinal, kind, \
     subject, statement, message_id FROM chapter_notes WHERE status = 'ok' AND item IS NOT NULL \
     ORDER BY source_id, chat_id, last_ordinal, ordinal";

/// One chat's dialogue within a range of positions.
pub(super) fn dialogue_between(first: i64, last: i64) -> Statement {
    (
        "SELECT source_id, chat_id, id, ordinal, role, dialogue_text, created_at, node \
         FROM messages WHERE has_dialogue \
         AND (role = 'assistant' OR (role = 'user' AND origin = 'person')) \
         AND ordinal >= $first AND ordinal <= $last ORDER BY ordinal"
            .into(),
        BTreeMap::from([
            ("first".into(), Scalar::Integer(first)),
            ("last".into(), Scalar::Integer(last)),
        ]),
    )
}

#[cfg(test)]
pub(super) fn all() -> Vec<Statement> {
    let words = vec!["release".to_owned()];
    vec![
        tally(Facet::Choice, Some("technology"), &words),
        tally(Facet::Friction, None, &[]),
        tally(Facet::Topic, None, &words),
        references(Some("file"), &words),
        references(None, &[]),
        noted_chapters(&["friction", "choice"], &words),
        noted_chapters(&[], &[]),
        cited_places(&[Facet::Goal, Facet::Friction], &words),
        cited_places(&[], &[]),
        (CHAPTER_NOTES.into(), BTreeMap::new()),
        dialogue_between(3, 40),
    ]
}
