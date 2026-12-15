//! Rungs 0 and 1: the fixed lookups, each a constant parameterized query
//! over the analytical views, run through the service's validated SQL path
//! with its restricted login, within the question's scope. Words become
//! bound `LIKE` patterns; nothing a plan says becomes SQL text.
use super::answer::{Figure, Item};
use super::plan::{Facet, NoteKind};
use super::run::Run;
use super::statements;
use crate::AppError;
use crate::analytics::{ChatRef, FieldCoverage, Limits, Query, QueryScope, ResultSet, Scalar};
use std::collections::BTreeMap;

/// Rows of text one lookup returns.
pub(super) const MAX_ROWS: u32 = 200;
/// Topics one lookup counts.
const MAX_TOPICS: u32 = 40;
/// How long one lookup may take, in milliseconds.
const TIMEOUT_MS: u32 = 30_000;

/// What one lookup found.
#[derive(Default)]
pub(super) struct Found {
    pub items: Vec<Item>,
    pub figures: Vec<Figure>,
    pub truncated: bool,
    pub coverage: Vec<FieldCoverage>,
    pub revision: Option<String>,
}

pub(super) async fn memory(run: &mut Run<'_>, words: &[String]) -> Result<Found, AppError> {
    let (sql, parameters) = statements::memory(words, run.scope.projects.as_deref());
    // Memory is read by what it says, not by the chats in the period.
    let result = run.query(sql, parameters, None, MAX_ROWS).await?;
    let mut found = found(&result);
    for row in &result.rows {
        let field = |name: &str| text(&result, row, name);
        let item = run.item(Item {
            kind: field("kind").unwrap_or_else(|| "memory".into()),
            text: field("body").unwrap_or_default(),
            source_id: field("source_id").unwrap_or_default(),
            node: field("node"),
            chat_id: field("chat_id"),
            record_id: field("id"),
            at: field("recorded_at"),
            ..blank()
        });
        found.items.push(item);
    }
    Ok(found)
}

pub(super) async fn facts(
    run: &mut Run<'_>,
    facet: Facet,
    value: Option<&str>,
    words: &[String],
    chats: Option<Vec<ChatRef>>,
) -> Result<Found, AppError> {
    let (sql, parameters) = statements::facts(facet, value, words);
    let scope = run.narrowed(chats);
    let result = run.query(sql, parameters, Some(scope), MAX_ROWS).await?;
    let mut found = found(&result);
    for row in &result.rows {
        let field = |name: &str| text(&result, row, name);
        let subject = field("subject");
        let statement = field("statement").unwrap_or_default();
        let item = run.item(Item {
            kind: field("facet").unwrap_or_default(),
            value: field("value"),
            text: subject.map_or(statement.clone(), |subject| {
                format!("{subject}: {statement}")
            }),
            quote: field("quote"),
            source_id: field("source_id").unwrap_or_default(),
            node: field("node"),
            chat_id: field("chat_id"),
            message_id: field("message_id"),
            at: field("written_at"),
            state: field("state"),
            ..blank()
        });
        found.items.push(item);
    }
    Ok(found)
}

pub(super) async fn notes(
    run: &mut Run<'_>,
    note: Option<NoteKind>,
    words: &[String],
    chats: Option<Vec<ChatRef>>,
) -> Result<Found, AppError> {
    let (sql, parameters) = statements::notes(note, words);
    let scope = run.narrowed(chats);
    let result = run.query(sql, parameters, Some(scope), MAX_ROWS).await?;
    let mut found = found(&result);
    for row in &result.rows {
        let field = |name: &str| text(&result, row, name);
        let statement = field("statement").unwrap_or_default();
        let item = run.item(Item {
            kind: field("kind").unwrap_or_default(),
            value: field("value"),
            text: field("subject").map_or(statement.clone(), |s| format!("{s}: {statement}")),
            quote: field("quote"),
            source_id: field("source_id").unwrap_or_default(),
            node: field("node"),
            chat_id: field("chat_id"),
            message_id: field("message_id"),
            at: field("written_at"),
            ..blank()
        });
        found.items.push(item);
    }
    Ok(found)
}

pub(super) async fn summaries(
    run: &mut Run<'_>,
    words: &[String],
    chats: Option<Vec<ChatRef>>,
) -> Result<Found, AppError> {
    let (sql, parameters) = statements::summaries(words);
    let scope = run.narrowed(chats);
    let result = run.query(sql, parameters, Some(scope), MAX_ROWS).await?;
    let mut found = found(&result);
    for row in &result.rows {
        let field = |name: &str| text(&result, row, name);
        let item = run.item(Item {
            kind: "summary".into(),
            text: field("statement").unwrap_or_default(),
            source_id: field("source_id").unwrap_or_default(),
            node: field("node"),
            chat_id: field("chat_id"),
            at: field("written_at"),
            ..blank()
        });
        found.items.push(item);
    }
    Ok(found)
}

/// Topics and how many chats each covers. Topic phrases come from the
/// annotations today; a topic hierarchy's views take their place here
/// when they exist, behind the same step.
pub(super) async fn topics(run: &mut Run<'_>, words: &[String]) -> Result<Found, AppError> {
    let ((counts, parameters), (rows, _)) = statements::topics(words);
    let scope = run.scope.clone();
    let counted = run
        .query(counts, parameters.clone(), Some(scope.clone()), MAX_TOPICS)
        .await?;
    let mut found = found(&counted);
    for row in &counted.rows {
        let (Some(topic), Some(chats)) =
            (text(&counted, row, "topic"), number(&counted, row, "chats"))
        else {
            continue;
        };
        let figure = run.figure(&format!("chats about {topic}"), chats, "chats");
        found.figures.push(figure);
    }
    let listed = run.query(rows, parameters, Some(scope), MAX_ROWS).await?;
    found.truncated |= listed.truncated;
    for row in &listed.rows {
        let field = |name: &str| text(&listed, row, name);
        let item = run.item(Item {
            kind: "topic".into(),
            text: field("subject").unwrap_or_default(),
            quote: field("quote"),
            source_id: field("source_id").unwrap_or_default(),
            node: field("node"),
            chat_id: field("chat_id"),
            message_id: field("message_id"),
            at: field("written_at"),
            ..blank()
        });
        found.items.push(item);
    }
    Ok(found)
}

/// The scope's most recently updated chats.
pub(super) async fn latest_chats(run: &mut Run<'_>, count: u32) -> Result<Vec<ChatRef>, AppError> {
    let scope = run.scope.clone();
    let result = run
        .query(
            statements::LATEST_CHATS.into(),
            BTreeMap::new(),
            Some(scope),
            count,
        )
        .await?;
    Ok(result
        .rows
        .iter()
        .filter_map(|row| {
            Some(ChatRef {
                source_id: text(&result, row, "source_id")?,
                chat_id: text(&result, row, "id")?,
            })
        })
        .collect())
}

pub(super) fn query_of(
    nodes: Option<Vec<String>>,
    sql: String,
    parameters: BTreeMap<String, Scalar>,
    selection: Option<QueryScope>,
    max_rows: u32,
) -> Query {
    Query {
        nodes,
        selection,
        sql,
        parameters,
        limits: Limits {
            max_rows,
            max_bytes: 4_000_000,
            timeout_ms: TIMEOUT_MS,
        },
    }
}

fn found(result: &ResultSet) -> Found {
    Found {
        truncated: result.truncated,
        coverage: result.provenance.coverage.clone(),
        revision: Some(result.provenance.source_revision.clone()),
        ..Found::default()
    }
}

pub(super) fn blank() -> Item {
    Item {
        handle: String::new(),
        kind: String::new(),
        value: None,
        text: String::new(),
        quote: None,
        source_id: String::new(),
        node: None,
        chat_id: None,
        message_id: None,
        record_id: None,
        at: None,
        state: None,
    }
}

pub(super) fn column(result: &ResultSet, name: &str) -> Option<usize> {
    result.columns.iter().position(|column| column.name == name)
}

pub(super) fn text(result: &ResultSet, row: &[Scalar], name: &str) -> Option<String> {
    match row.get(column(result, name)?)? {
        Scalar::Text(text) => Some(text.clone()).filter(|text| !text.is_empty()),
        Scalar::Integer(value) => Some(value.to_string()),
        Scalar::Number(value) => Some(value.to_string()),
        Scalar::Boolean(value) => Some(value.to_string()),
        Scalar::Null => None,
    }
}

pub(super) fn number(result: &ResultSet, row: &[Scalar], name: &str) -> Option<f64> {
    scalar_number(row.get(column(result, name)?)?)
}

pub(super) fn scalar_number(value: &Scalar) -> Option<f64> {
    match value {
        #[expect(clippy::cast_precision_loss, reason = "a figure shown to a reader")]
        Scalar::Integer(value) => Some(*value as f64),
        Scalar::Number(value) if value.is_finite() => Some(*value),
        Scalar::Text(text) => text.parse::<f64>().ok().filter(|value| value.is_finite()),
        _ => None,
    }
}
