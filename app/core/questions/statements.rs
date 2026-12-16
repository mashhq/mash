//! The fixed statements the lookups run: constant SQL over the analytical
//! views with every word and value bound as a parameter. Each passes the
//! service's SQL validator like any other query (a test checks them all)
//! and runs with its restricted login.
use super::plan::{Facet, NoteKind};
use crate::analytics::Scalar;
use std::collections::BTreeMap;
use std::fmt::Write as _;

pub(super) type Statement = (String, BTreeMap<String, Scalar>);

/// What a claim or note says, as words are matched against.
pub(super) const SAID: &str =
    "coalesce(subject, '') || ' ' || coalesce(statement, '') || ' ' || coalesce(quote, '')";

pub(super) fn memory(words: &[String], projects: Option<&[String]>) -> Statement {
    let mut parameters = BTreeMap::new();
    let mut sql = String::from(
        "SELECT source_id, id, kind, body, chat_id, recorded_at, machine AS node FROM memory_records \
         WHERE ended_at IS NULL AND effective_state IS DISTINCT FROM 'withdrawn'",
    );
    if let Some(projects) = projects {
        sql.push_str(" AND (scope_kind = 'personal'");
        for (index, project) in projects.iter().take(16).enumerate() {
            let name = format!("project{index}");
            let _ = write!(sql, " OR project = ${name}");
            parameters.insert(name, Scalar::Text(project.clone()));
        }
        sql.push(')');
    }
    matching(&mut sql, &mut parameters, "body", words);
    sql.push_str(" ORDER BY recorded_at DESC, source_id, id");
    (sql, parameters)
}

pub(super) fn facts(facet: Facet, value: Option<&str>, words: &[String]) -> Statement {
    let mut parameters = BTreeMap::from([("facet".into(), Scalar::Text(facet.name().into()))]);
    let mut sql = String::from(
        "SELECT source_id, chat_id, facet, value, subject, statement, message_id, quote, state, \
         written_at, node FROM annotation_facts \
         WHERE latest AND state IN ('current', 'stale') AND facet = $facet",
    );
    if let Some(value) = value {
        sql.push_str(" AND lower(value) = $value");
        parameters.insert("value".into(), Scalar::Text(value.to_lowercase()));
    }
    matching(&mut sql, &mut parameters, SAID, words);
    sql.push_str(" ORDER BY written_at DESC, source_id, chat_id, ordinal");
    (sql, parameters)
}

pub(super) fn notes(note: Option<NoteKind>, words: &[String]) -> Statement {
    let mut parameters = BTreeMap::new();
    let mut sql = String::from(
        "SELECT source_id, chat_id, chapter, last_ordinal, ordinal, kind, value, subject, \
         statement, message_id, quote, written_at, node FROM chapter_notes \
         WHERE status = 'ok' AND item IS NOT NULL",
    );
    if let Some(note) = note {
        sql.push_str(" AND kind = $kind");
        parameters.insert("kind".into(), Scalar::Text(note.name().into()));
    }
    matching(&mut sql, &mut parameters, SAID, words);
    // In the order each chat went: a sequence reads them so.
    sql.push_str(" ORDER BY source_id, chat_id, last_ordinal, ordinal");
    (sql, parameters)
}

pub(super) fn summaries(words: &[String]) -> Statement {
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
pub(super) fn topics(words: &[String]) -> (Statement, Statement) {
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

/// The chats of the matched topics (`near` 0), and of the topics beside
/// and above them (`near` 1), which a chapter search moves on to.
pub(super) fn topic_chats(words: &[String]) -> Statement {
    let mut parameters = BTreeMap::new();
    let matched = matched_topics(&mut parameters, words);
    let sql = format!(
        "SELECT source_id, chat_id, min(node) AS node, \
         min(CASE WHEN topic_id IN ({matched}) THEN 0 ELSE 1 END) AS near, max(phrases) AS phrases \
         FROM chat_topics WHERE topic_id IN ({matched}) \
         OR topic_id IN (SELECT s.topic_id FROM topics s JOIN topics m ON s.parent_id = m.parent_id \
         WHERE m.topic_id IN ({matched})) \
         OR topic_id IN (SELECT parent_id FROM topics WHERE topic_id IN ({matched})) \
         GROUP BY source_id, chat_id ORDER BY near, phrases DESC, source_id, chat_id"
    );
    (sql, parameters)
}

/// The scope's most recently updated chats.
pub(super) const LATEST_CHATS: &str = "SELECT source_id, id, node FROM chats WHERE NOT is_subagent \
     ORDER BY updated_at DESC, source_id, id";

/// One chat's dialogue, the person's and the agent's, in order.
pub(super) const DIALOGUE: &str = "SELECT source_id, chat_id, id, ordinal, role, dialogue_text, created_at, node \
     FROM messages WHERE has_dialogue AND (role = 'assistant' OR (role = 'user' AND origin = 'person')) \
     ORDER BY ordinal";

/// The sources (machines' instances) the caller may read, by machine.
pub(super) const SOURCES: &str = "SELECT id, node FROM sources";

/// How many of the scope's chats have notes, by state.
pub(super) const COVERAGE: &str = "SELECT field, state, count(*) AS chats FROM coverage \
     WHERE field IN ('annotations', 'chapter_notes', 'topics', 'topic_hierarchy', 'subjects') \
     GROUP BY field, state";

/// Each `words` pattern, any of them, as bound `LIKE` parameters.
pub(super) fn matching(
    sql: &mut String,
    parameters: &mut BTreeMap<String, Scalar>,
    column: &str,
    words: &[String],
) {
    if words.is_empty() {
        return;
    }
    let tests: Vec<String> = words
        .iter()
        .enumerate()
        .map(|(index, word)| {
            let name = format!("word{index}");
            parameters.insert(name.clone(), Scalar::Text(format!("%{}%", escaped(word))));
            format!("lower({column}) LIKE ${name}")
        })
        .collect();
    let _ = write!(sql, " AND ({})", tests.join(" OR "));
}

fn escaped(word: &str) -> String {
    let mut escaped = String::with_capacity(word.len());
    for character in word.trim().to_lowercase().chars() {
        if matches!(character, '%' | '_' | '\\') {
            escaped.push('\\');
        }
        escaped.push(character);
    }
    escaped
}

#[cfg(test)]
pub(super) fn all() -> Vec<Statement> {
    let words = vec!["release".to_owned(), "50%_off".to_owned()];
    let projects = vec!["https://github.com/a/b.git".to_owned()];
    let (counts, rows) = topics(&words);
    let mut all = vec![
        memory(&words, Some(&projects)),
        memory(&[], None),
        facts(Facet::Choice, Some("design"), &words),
        facts(Facet::Friction, None, &[]),
        notes(Some(NoteKind::Sentence), &words),
        notes(None, &[]),
        summaries(&words),
        counts,
        rows,
        topics(&[]).0,
        topic_chats(&words),
    ];
    for sql in [LATEST_CHATS, DIALOGUE, COVERAGE, SOURCES] {
        all.push((sql.to_owned(), BTreeMap::new()));
    }
    all.extend(super::statements_search::all());
    all
}
