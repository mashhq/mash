//! Shared, fixed queries for coverage. Lookup text becomes a bound parameter.
use super::Scalar;
use std::{collections::BTreeMap, fmt::Write as _};

pub type Statement = (String, BTreeMap<String, Scalar>);

/// The sources (machines' instances) the caller may read, by machine.
pub const SOURCES: &str = "SELECT id, node FROM sources";

/// How many of the scope's chats have notes, by state.
pub const COVERAGE: &str = "SELECT field, state, count(*) AS chats FROM coverage \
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
