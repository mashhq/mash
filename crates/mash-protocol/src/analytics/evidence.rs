//! Shared, fixed queries for grounded notes and coverage. Lookup text becomes a bound parameter.
use super::Scalar;
use std::{collections::BTreeMap, fmt::Write as _};

pub type Statement = (String, BTreeMap<String, Scalar>);

/// What a claim or note says, as words are matched against.
pub const SAID: &str =
    "coalesce(subject, '') || ' ' || coalesce(statement, '') || ' ' || coalesce(quote, '')";

pub fn facts(facet: &str, value: Option<&str>, words: &[String]) -> Statement {
    let mut parameters = BTreeMap::from([("facet".into(), Scalar::Text(facet.into()))]);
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

pub fn notes(note: Option<&str>, words: &[String]) -> Statement {
    let mut parameters = BTreeMap::new();
    let mut sql = String::from(
        "SELECT source_id, chat_id, chapter, last_ordinal, ordinal, kind, value, subject, \
         statement, message_id, quote, written_at, node FROM chapter_notes \
         WHERE status = 'ok' AND item IS NOT NULL",
    );
    if let Some(note) = note {
        sql.push_str(" AND kind = $kind");
        parameters.insert("kind".into(), Scalar::Text(note.into()));
    }
    matching(&mut sql, &mut parameters, SAID, words);
    // In the order each chat went: a sequence reads them so.
    sql.push_str(" ORDER BY source_id, chat_id, last_ordinal, ordinal");
    (sql, parameters)
}

/// The sources (machines' instances) the caller may read, by machine.
pub const SOURCES: &str = "SELECT id, node FROM sources";

/// How many of the scope's chats have notes, by state.
pub const COVERAGE: &str = "SELECT field, state, count(*) AS chats FROM coverage \
     WHERE field IN ('annotations', 'chapter_notes', 'topics', 'topic_hierarchy', 'subjects') \
     GROUP BY field, state";

/// Each `words` pattern, any of them, as bound `LIKE` parameters.
pub fn matching(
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
