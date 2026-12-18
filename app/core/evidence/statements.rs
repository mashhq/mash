//! The fixed statements the lookups run: constant SQL over the analytical
//! views with every word and value bound as a parameter. Each passes the
//! service's SQL validator like any other query (a test checks them all)
//! and runs with its restricted login.
use super::types::{Facet, NoteKind};
use crate::analytics::Scalar;
use std::collections::BTreeMap;

pub(crate) use crate::analytics::evidence::{COVERAGE, SAID, SOURCES, Statement, matching};

pub(crate) fn facts(facet: Facet, value: Option<&str>, words: &[String]) -> Statement {
    crate::analytics::evidence::facts(facet.name(), value, words)
}

pub(crate) fn notes(note: Option<NoteKind>, words: &[String]) -> Statement {
    crate::analytics::evidence::notes(note.map(NoteKind::name), words)
}

pub(crate) fn summaries(words: &[String]) -> Statement {
    let mut parameters = BTreeMap::new();
    let mut sql = String::from(
        "SELECT source_id, chat_id, ordinal, statement, written_at, node FROM chat_summaries WHERE TRUE",
    );
    matching(&mut sql, &mut parameters, "statement", words);
    sql.push_str(" ORDER BY written_at DESC, source_id, chat_id, ordinal");
    (sql, parameters)
}

/// The ids of the topics the words match: by a topic's name or
/// description, or by a phrase placed in it; with no words, the top
/// topics.
fn matched_topics(parameters: &mut BTreeMap<String, Scalar>, words: &[String]) -> String {
    if words.is_empty() {
        return "SELECT topic_id FROM topics WHERE top".into();
    }
    let mut named = String::from("SELECT topic_id FROM topics WHERE TRUE");
    matching(
        &mut named,
        parameters,
        "coalesce(title, '') || ' ' || coalesce(description, '')",
        words,
    );
    let mut phrased = String::from("SELECT topic_id FROM topic_phrases WHERE topic_id IS NOT NULL");
    matching(&mut phrased, parameters, "phrase", words);
    format!("{named} UNION {phrased}")
}

/// The matched topics of the history's topic hierarchy and how many chats
/// each covers, at every level; then the topic phrases of their chats, each
/// citing a message, with the topic it is counted under.
pub(crate) fn topics(words: &[String]) -> (Statement, Statement) {
    let mut parameters = BTreeMap::new();
    let matched = matched_topics(&mut parameters, words);
    let counts = format!(
        "SELECT topic_id, level, parent_id, chats, coalesce(title, \
         (SELECT min(p.phrase) FROM topic_phrases p WHERE p.topic_id = t.topic_id)) AS topic \
         FROM topics t WHERE topic_id IN ({matched}) ORDER BY chats DESC, level DESC, topic_id"
    );
    let rows = format!(
        "SELECT f.source_id, f.chat_id, f.subject, f.statement, f.message_id, f.quote, f.written_at, \
         f.node, c.title AS topic FROM annotation_facts f JOIN chat_topics c \
         ON c.source_id = f.source_id AND c.chat_id = f.chat_id \
         WHERE f.latest AND f.state IN ('current', 'stale') AND f.facet = 'topic' \
         AND f.subject IS NOT NULL AND c.topic_id IN ({matched}) \
         ORDER BY f.written_at DESC, f.source_id, f.chat_id, c.level DESC"
    );
    ((counts, parameters.clone()), (rows, parameters))
}

#[cfg(test)]
pub(crate) fn all() -> Vec<Statement> {
    let words = vec!["release".to_owned(), "50%_off".to_owned()];
    let (counts, rows) = topics(&words);
    let mut all = vec![
        facts(Facet::Choice, Some("design"), &words),
        facts(Facet::Friction, None, &[]),
        notes(Some(NoteKind::Sentence), &words),
        notes(None, &[]),
        summaries(&words),
        counts,
        rows,
        topics(&[]).0,
    ];
    for sql in [COVERAGE, SOURCES] {
        all.push((sql.to_owned(), BTreeMap::new()));
    }
    all.extend(super::statements_search::all());
    all
}
