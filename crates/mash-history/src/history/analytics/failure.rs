//! Explain a failed analytical query in the terms of the person's own SQL.
//!
//! The service runs a checked query inside generated scope CTEs, with its
//! tables, CTEs and parameters renamed. A mistake in the query, told apart by
//! its SQLSTATE class, is the caller's to fix: it answers as a final usage
//! error in PostgreSQL's words, with any position moved back onto the query as
//! written. Nothing names the wrapper, its relations, schemas or roles, and a
//! data error never repeats a value, which could come from any row the
//! database read. A failure the wrapper caused, and every other failure, keeps
//! the generic database error and its retry classification.
use super::{schema, sql::CheckedQuery};
use crate::{AppError, history::database};
use sqlx::postgres::{PgDatabaseError, PgErrorPosition};
use std::{fmt::Write, time::Duration};

#[cfg(test)]
mod tests;

/// The statement as it was sent to the database.
pub(super) struct Sent<'a> {
    /// The query as the person wrote it.
    pub written: &'a str,
    pub checked: &'a CheckedQuery,
    /// How many characters of the statement precede `checked.sql`.
    pub offset: usize,
    pub timeout_ms: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Class {
    /// The query names something that is not there, or cannot be run as
    /// written: syntax, names, types, grouping and unsupported features.
    Mistake,
    /// A value could not be computed: a cast, division by zero, a range.
    Data,
    /// The query needs more memory or planning than analytics allows.
    Resource,
    /// The statement reached its time limit.
    Timeout,
    /// The query reached for something the restricted reader may not read.
    Denied,
    Other,
}

fn class(code: &str) -> Class {
    match code {
        "57014" => Class::Timeout,
        "42501" => Class::Denied,
        "53200" | "53400" => Class::Resource,
        "0A000" | "21000" | "25006" => Class::Mistake,
        _ if code.starts_with("54") => Class::Resource,
        _ if code.starts_with("42") => Class::Mistake,
        _ if code.starts_with("22") => Class::Data,
        _ => Class::Other,
    }
}

pub(super) fn explain(error: sqlx::Error, sent: &Sent<'_>) -> AppError {
    let Some(postgres) = error
        .as_database_error()
        .and_then(|database| database.try_downcast_ref::<PgDatabaseError>())
    else {
        return database(error);
    };
    let spot = match postgres.position() {
        Some(PgErrorPosition::Original(position)) => {
            let index = position.saturating_sub(1).checked_sub(sent.offset);
            match index {
                Some(index) if index < sent.checked.sql.chars().count() => Spot::Query(index),
                _ => Spot::Wrapper,
            }
        }
        Some(PgErrorPosition::Internal { .. }) | None => Spot::Unknown,
    };
    let explained = match class(postgres.code()) {
        Class::Other => None,
        // The wrapper, not the query, failed to compile: Mash's own fault.
        Class::Mistake if spot == Spot::Wrapper => None,
        Class::Timeout => Some(AppError::query_timeout(Duration::from_millis(u64::from(
            sent.timeout_ms,
        )))),
        Class::Denied => Some(AppError::usage(format!(
            "the query reaches for something analytics does not permit; read only these views and the query's own WITH names: {}",
            super::sql::TABLES.join(", ")
        ))),
        Class::Resource => Some(AppError::usage(
            "the query needs more memory or planning than analytics allows; aggregate earlier, select fewer columns, or narrow its period or machines",
        )),
        Class::Data => Some(AppError::usage(data(postgres, &spot, sent))),
        Class::Mistake => Some(AppError::usage(mistake(postgres, &spot, sent))),
    };
    explained.unwrap_or_else(|| database(error))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Spot {
    /// A character index into `checked.sql`.
    Query(usize),
    /// A position in the generated statement around the query.
    Wrapper,
    Unknown,
}

/// A value error with every quoted value removed: the value may come from
/// any row the database read while running the query.
fn data(postgres: &PgDatabaseError, spot: &Spot, sent: &Sent<'_>) -> String {
    let mut message = String::new();
    let mut quoted = false;
    for character in postgres.message().chars() {
        if character == '"' {
            if !quoted {
                message.push_str("\"…\"");
            }
            quoted = !quoted;
        } else if !quoted {
            message.push(character);
        }
    }
    // Bytes that do not decode are shown as hexadecimal.
    let message: Vec<&str> = message
        .split(' ')
        .map(|word| if word.starts_with("0x") { "…" } else { word })
        .collect();
    let mut message = bounded(&message.join(" "));
    if let Spot::Query(index) = spot
        && let Some((_, place)) = locate(*index, sent)
    {
        message.push_str(&place);
    }
    message
}

fn mistake(postgres: &PgDatabaseError, spot: &Spot, sent: &Sent<'_>) -> String {
    let located = match spot {
        Spot::Query(index) => locate(*index, sent),
        Spot::Wrapper | Spot::Unknown => None,
    };
    let mut message = public(postgres.message(), sent)
        .unwrap_or_else(|| "the query cannot be run as written".into());
    if let Some((_, place)) = &located {
        message.push_str(place);
    }
    for extra in [postgres.detail(), postgres.hint()].into_iter().flatten() {
        if let Some(extra) = public(extra, sent) {
            message.push_str(". ");
            message.push_str(extra.trim_end_matches('.'));
        }
    }
    if postgres.code() == "42703"
        && let Some((name, _)) = &located
    {
        message.push_str(". ");
        message.push_str(&columns(name, sent));
    } else if postgres.code() == "42P01" {
        let _ = write!(
            message,
            ". Analytics reads these views, and the query's own WITH names: {}",
            super::sql::TABLES.join(", ")
        );
    }
    let mut message = bounded_to(&message, 3800);
    if !message.ends_with('.') {
        message.push('.');
    }
    message
}

/// What to read instead of a column that does not exist: where that name is,
/// or the nearest name, and the columns of the views the query reads.
fn columns(reference: &str, sent: &Sent<'_>) -> String {
    let name = reference.rsplit('.').next().unwrap_or(reference);
    let name = name.trim_matches('"').to_ascii_lowercase();
    let catalogue = schema::schema();
    let read: Vec<_> = catalogue
        .tables
        .iter()
        .filter(|table| sent.checked.tables.contains(&table.name))
        .collect();
    let elsewhere: Vec<&str> = catalogue
        .tables
        .iter()
        .filter(|table| !sent.checked.tables.contains(&table.name))
        .filter(|table| table.columns.iter().any(|column| column.name == name))
        .map(|table| table.name.as_str())
        .collect();
    let mut advice = String::new();
    if !elsewhere.is_empty() {
        let reading: Vec<&str> = read.iter().map(|table| table.name.as_str()).collect();
        let _ = write!(
            advice,
            "{name} is a column of {}, not of {}",
            elsewhere.join(", "),
            reading.join(", ")
        );
    } else if let Some(nearest) = closest(
        &name,
        read.iter()
            .flat_map(|table| table.columns.iter().map(|column| column.name.as_str())),
    ) {
        let _ = write!(advice, "Did you mean {nearest}?");
    }
    for table in read {
        if !advice.is_empty() {
            advice.push_str(if advice.ends_with('?') { " " } else { ". " });
        }
        let names: Vec<&str> = table
            .columns
            .iter()
            .map(|column| column.name.as_str())
            .collect();
        let _ = write!(advice, "{} has columns: {}", table.name, names.join(", "));
    }
    advice
}

/// The nearest of `candidates` to `name` by edit distance, when it is near
/// enough to be a likely misspelling.
pub(super) fn closest<'a>(
    name: &str,
    candidates: impl Iterator<Item = &'a str>,
) -> Option<&'a str> {
    let name = name.to_ascii_lowercase();
    let allowed = (name.chars().count() / 3).max(1);
    candidates
        .map(|candidate| (distance(&name, candidate), candidate))
        .filter(|(distance, _)| *distance <= allowed && *distance > 0)
        .min_by_key(|(distance, _)| *distance)
        .map(|(_, candidate)| candidate)
}

/// Edit distance counting a swap of neighbouring characters as one edit.
fn distance(left: &str, right: &str) -> usize {
    let left: Vec<char> = left.chars().collect();
    let right: Vec<char> = right.chars().collect();
    let mut rows = vec![(0..=right.len()).collect::<Vec<usize>>()];
    for row in 1..=left.len() {
        let mut current = vec![row];
        for column in 1..=right.len() {
            let mut best = (rows[row - 1][column - 1]
                + usize::from(left[row - 1] != right[column - 1]))
            .min(rows[row - 1][column] + 1)
            .min(current[column - 1] + 1);
            if row > 1
                && column > 1
                && left[row - 1] == right[column - 2]
                && left[row - 2] == right[column - 1]
            {
                best = best.min(rows[row - 2][column - 2] + 1);
            }
            current.push(best);
        }
        rows.push(current);
    }
    rows[left.len()][right.len()]
}

/// The reference at `index` in the checked query and where it is in the
/// query as written, as " (line L, column C)".
fn locate(index: usize, sent: &Sent<'_>) -> Option<(String, String)> {
    let checked: Vec<char> = sent.checked.sql.chars().collect();
    let reference = reference_at(&checked, index)?;
    let word = public(&reference, sent)?;
    // The same reference's place among its namesakes, counted in both texts.
    let before: String = checked[..index].iter().collect();
    let nth = occurrences(&before, &reference).len();
    let found = occurrences(sent.written, &word);
    let start = found.get(nth).or_else(|| found.first())?;
    let prefix = &sent.written[..*start];
    let line = prefix.matches('\n').count() + 1;
    let column = prefix.rsplit('\n').next().unwrap_or(prefix).chars().count() + 1;
    Some((word, format!(" (line {line}, column {column})")))
}

fn identifier_character(character: char) -> bool {
    character.is_alphanumeric() || matches!(character, '_' | '$' | '.')
}

fn operator_character(character: char) -> bool {
    "+-*/<>=~!@#%^&|".contains(character)
}

/// The name, or the operator, that starts at `index`.
fn reference_at(text: &[char], index: usize) -> Option<String> {
    if text.get(index).copied().is_some_and(operator_character) {
        let operator: String = text[index..]
            .iter()
            .take_while(|character| operator_character(**character))
            .collect();
        return Some(operator);
    }
    let mut end = index;
    let mut quoted = false;
    while let Some(&character) = text.get(end) {
        if character == '"' {
            quoted = !quoted;
        } else if !quoted && !identifier_character(character) {
            break;
        }
        end += 1;
    }
    let reference: String = text.get(index..end)?.iter().collect();
    let reference = reference.trim_end_matches('.').to_owned();
    (!reference.is_empty()).then_some(reference)
}

/// Byte offsets where `word` starts as a whole word, ignoring ASCII case.
fn occurrences(text: &str, word: &str) -> Vec<usize> {
    let lower = text.to_ascii_lowercase();
    let word = word.to_ascii_lowercase();
    let mut found = Vec::new();
    let mut from = 0;
    while let Some(at) = lower.get(from..).and_then(|rest| rest.find(&word)) {
        let start = from + at;
        let end = start + word.len();
        // A name stands apart from the names around it; an operator from
        // the operator characters around it.
        let kind: fn(char) -> bool = if word.starts_with(operator_character) {
            operator_character
        } else {
            identifier_character
        };
        let bounded = |character: Option<char>| character.is_none_or(|c| !kind(c));
        if bounded(lower[..start].chars().next_back()) && bounded(lower[end..].chars().next()) {
            found.push(start);
        }
        from = start + word.len().max(1);
    }
    found
}

/// `text` with the generated names put back as the person wrote them, or
/// nothing when it would still name part of the wrapper.
fn public(text: &str, sent: &Sent<'_>) -> Option<String> {
    let mut result = String::new();
    let mut word = String::new();
    for character in text.chars().chain(std::iter::once('\0')) {
        if character.is_alphanumeric() || matches!(character, '_' | '$') {
            word.push(character);
            continue;
        }
        if !word.is_empty() {
            result.push_str(&rename(&word, character, sent)?);
            word.clear();
        }
        if character != '\0' {
            result.push(character);
        }
    }
    // A schema is named bare after the word "schema".
    let lower = result.to_ascii_lowercase();
    if lower.contains("schema mash") || lower.contains("schema \"mash") {
        return None;
    }
    Some(bounded(&result))
}

fn rename(word: &str, next: char, sent: &Sent<'_>) -> Option<String> {
    let lower = word.to_ascii_lowercase();
    if let Some(table) = lower.strip_prefix("mash_query_data_") {
        return Some(table.to_owned());
    }
    if lower.starts_with("mash_query_cte_") {
        return sent.checked.ctes.get(&lower).cloned();
    }
    if let Some(number) = word.strip_prefix('$')
        && let Ok(number) = number.parse::<usize>()
    {
        let name = sent.checked.parameters.get(number.checked_sub(3)?)?;
        return Some(format!("${name}"));
    }
    let internal = lower.starts_with("mash_query")
        || lower.starts_with("mash_analytics")
        || lower.starts_with("pg_")
        || (lower == "mash" && next == '.');
    (!internal).then(|| word.to_owned())
}

fn bounded(text: &str) -> String {
    bounded_to(text, 600)
}

fn bounded_to(text: &str, limit: usize) -> String {
    if text.len() <= limit {
        return text.to_owned();
    }
    let mut end = limit;
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    format!("{}…", &text[..end])
}
