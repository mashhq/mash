//! Notes and measures use the existing scoped analytical reader.
use super::{Context, MAX_RESULT, Reader, clip, line, parse, read_error};
use axum::{
    Json,
    extract::{Extension, State},
};
use mash_model::redaction::Policy;
use mash_protocol::analytics::{
    ChatRef, Limits, Query, QueryScope, ResultSet, Scalar,
    builder::{self, Dimension, Grain},
    evidence,
};
use std::{collections::BTreeMap, fmt::Write as _};

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct Note {
    kind: Facet,
    choice_kind: Option<Choice>,
    about: Option<String>,
    from: Option<String>,
    to: Option<String>,
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct Chapter {
    about: Option<String>,
    chat_id: Option<String>,
    from: Option<String>,
    to: Option<String>,
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct Time {
    by: Group,
    from: String,
    to: Option<String>,
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct Coverage {
    from: Option<String>,
    to: Option<String>,
}

#[derive(serde::Deserialize)]
#[serde(rename_all = "snake_case")]
enum Facet {
    Goal,
    Outcome,
    Friction,
    Choice,
    Topic,
}

impl Facet {
    const fn name(&self) -> &'static str {
        match self {
            Self::Goal => "goal",
            Self::Outcome => "outcome",
            Self::Friction => "friction",
            Self::Choice => "choice",
            Self::Topic => "topic",
        }
    }
}

#[derive(serde::Deserialize)]
#[serde(rename_all = "snake_case")]
enum Choice {
    Design,
    Technology,
    Process,
}

impl Choice {
    const fn name(&self) -> &'static str {
        match self {
            Self::Design => "design",
            Self::Technology => "technology",
            Self::Process => "process",
        }
    }
}

#[derive(Clone, Copy, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
enum Group {
    Agent,
    Project,
    Day,
    Program,
}

pub(super) async fn run(
    context: &Context,
    reader: &mut Reader,
    name: &str,
    arguments: &str,
) -> Result<String, String> {
    match name {
        "notes" => {
            let input: Note = parse(arguments)?;
            let scope = scope(reader, input.from.as_deref(), input.to.as_deref())?;
            let value = match input.kind {
                Facet::Choice => input.choice_kind.as_ref().map(Choice::name),
                _ => None,
            };
            notes(
                context,
                reader,
                scope,
                evidence::facts(input.kind.name(), value, &words(input.about.as_deref())),
            )
            .await
        }
        "chapter_notes" => {
            let input: Chapter = parse(arguments)?;
            let mut scope = scope(reader, input.from.as_deref(), input.to.as_deref())?;
            if let Some(chat) = super::given(input.chat_id) {
                let source = source_of(context).await?.ok_or_else(|| {
                    "This machine's chats are not in the history database.".to_owned()
                })?;
                scope.chats = Some(vec![ChatRef {
                    source_id: source,
                    chat_id: chat,
                }]);
            }
            notes(
                context,
                reader,
                scope,
                evidence::notes(None, &words(input.about.as_deref())),
            )
            .await
        }
        "time" => time(context, reader, parse(arguments)?).await,
        "coverage" => {
            let input: Coverage = parse(arguments)?;
            let scope = scope(reader, input.from.as_deref(), input.to.as_deref())?;
            let data = query(
                context,
                Some(scope),
                (evidence::COVERAGE.into(), BTreeMap::new()),
                50,
            )
            .await?;
            Ok(shown_rows(&data))
        }
        _ => Err("There is no such lookup.".to_owned()),
    }
}

fn words(text: Option<&str>) -> Vec<String> {
    text.unwrap_or_default()
        .split_whitespace()
        .filter(|word| word.chars().count() >= 2)
        .take(12)
        .map(|word| clip(word, 40).trim_end_matches('…').to_owned())
        .collect()
}

fn scope(reader: &Reader, from: Option<&str>, to: Option<&str>) -> Result<QueryScope, String> {
    let period = reader.period(from, to.or(from))?;
    Ok(QueryScope {
        start: period.after.map(|seconds| seconds * 1000),
        end: period.before.map(|seconds| seconds * 1000),
        ..Default::default()
    })
}

async fn query(
    context: &Context,
    selection: Option<QueryScope>,
    (sql, parameters): evidence::Statement,
    max_rows: u32,
) -> Result<ResultSet, String> {
    crate::analytics::query_data(
        &context.app,
        &context.identity,
        None,
        context.asking.clone(),
        &Query {
            sql,
            parameters,
            selection,
            nodes: None,
            limits: Limits {
                max_rows,
                max_bytes: 256_000,
                timeout_ms: 30_000,
            },
        },
    )
    .await
    .map_err(read_error)
}

async fn source_of(context: &Context) -> Result<Option<String>, String> {
    let result = query(
        context,
        None,
        (evidence::SOURCES.into(), BTreeMap::new()),
        1_024,
    )
    .await?;
    Ok(result.rows.iter().find_map(|row| {
        (text(&result, row, "node") == Some(context.identity.node_id.as_str()))
            .then(|| text(&result, row, "id"))
            .flatten()
            .map(str::to_owned)
    }))
}

async fn notes(
    context: &Context,
    reader: &mut Reader,
    scope: QueryScope,
    query_sql: evidence::Statement,
) -> Result<String, String> {
    let result = query(context, Some(scope), query_sql, 60).await?;
    let mut shown = String::new();
    for field in &result.provenance.coverage {
        let _ = writeln!(
            shown,
            "{}: {} of {} selected chats have current notes ({} old, {} none, {} excluded, {} failed).",
            field.field,
            field.current,
            field.chats,
            field.stale,
            field.missing,
            field.excluded,
            field.failed
        );
    }
    for row in &result.rows {
        let get = |name| text(&result, row, name);
        let facet = get("facet").or_else(|| get("kind")).unwrap_or("note");
        let mut entry = format!("- {facet}");
        if let Some(value) = get("value") {
            let _ = write!(entry, " ({})", line(&Policy::ON.text(value), 80));
        }
        let chat = get("chat_id");
        let node = get("node");
        let message = get("message_id");
        if let (Some(chat), Some(node)) = (chat, node) {
            let _ = write!(entry, " | chat_id={chat} | machine {node}");
        }
        if let Some(message) = message {
            let _ = write!(entry, " | message_id={message}");
        }
        for (field, limit) in [("subject", 140), ("statement", 400), ("quote", 200)] {
            if let Some(value) = get(field) {
                let _ = write!(entry, " | {}", line(&Policy::ON.text(value), limit));
            }
        }
        if shown.chars().count() + entry.chars().count() > MAX_RESULT - 200 {
            shown.push_str("More notes match than are shown; narrow the period or the words.\n");
            return Ok(shown);
        }
        if let (Some(node), Some(chat), Some(message)) = (node, chat, message) {
            reader.saw(node, chat, None, message);
        }
        let _ = writeln!(shown, "{entry}");
    }
    if result.truncated {
        shown.push_str("More notes match than are shown; narrow the period or the words.\n");
    }
    if result.rows.is_empty() {
        shown.push_str("No notes match in that period.\n");
    }
    Ok(shown)
}

pub(super) fn text<'a>(result: &ResultSet, row: &'a [Scalar], name: &str) -> Option<&'a str> {
    let index = result
        .columns
        .iter()
        .position(|column| column.name == name)?;
    match row.get(index)? {
        Scalar::Text(text) if !text.is_empty() => Some(text),
        _ => None,
    }
}

async fn time(context: &Context, reader: &Reader, input: Time) -> Result<String, String> {
    let scope = scope(reader, Some(&input.from), input.to.as_deref())?;
    let response = crate::analytics::builder_query(
        State(context.app.clone()),
        Extension(context.identity.clone()),
        None,
        context.asking.clone(),
        Ok(Json(time_request(reader, scope, input.by))),
    )
    .await
    .map_err(read_error)?;
    Ok(shown_rows(&response.0.result))
}

fn time_request(reader: &Reader, scope: QueryScope, group: Group) -> builder::Request {
    let limits = Limits {
        max_rows: 40,
        max_bytes: 128_000,
        timeout_ms: 30_000,
    };
    let mut request = builder::Request {
        selection: Some(scope),
        limits,
        limit: Some(40),
        ..Default::default()
    };
    if matches!(group, Group::Program) {
        request.grain = Some(Grain::ToolCalls);
        request.group_by = vec![Dimension::Field("program".into())];
        request.aggregates = [
            (
                builder::AggregateOp::Sum,
                Some("duration_ms".into()),
                "running_ms",
            ),
            (builder::AggregateOp::Count, None, "runs"),
        ]
        .into_iter()
        .map(|(op, field, alias)| builder::Aggregate {
            op,
            field,
            alias: alias.into(),
            percentile: None,
            filter: None,
        })
        .collect();
        request.order_by = vec![builder::Order {
            field: "running_ms".into(),
            direction: builder::Direction::Desc,
        }];
        return request;
    }
    request.grain = Some(Grain::Sessions);
    request.measures = ["sessions", "active_minutes", "busy_minutes"]
        .into_iter()
        .map(|name| builder::Measure {
            name: name.into(),
            alias: None,
            filter: None,
        })
        .collect();
    let (dimension, order, direction) = match group {
        Group::Agent => (
            Dimension::Field("agent".into()),
            "sessions",
            builder::Direction::Desc,
        ),
        Group::Project => (
            Dimension::Field("project".into()),
            "sessions",
            builder::Direction::Desc,
        ),
        Group::Day => {
            let offset = reader.zone.seconds();
            let timezone = if offset == 0 || offset % 3600 != 0 {
                "UTC".to_owned()
            } else {
                format!("Etc/GMT{:+}", -offset / 3600)
            };
            (
                Dimension::Computed(builder::ComputedDimension::Time {
                    field: "started_at".into(),
                    bucket: builder::TimeBucket::Day,
                    timezone,
                    alias: "period".into(),
                }),
                "period",
                builder::Direction::Asc,
            )
        }
        Group::Program => return request,
    };
    request.group_by = vec![dimension];
    request.order_by = vec![builder::Order {
        field: order.into(),
        direction,
    }];
    request
}

fn shown_rows(data: &ResultSet) -> String {
    let mut shown = String::new();
    for row in &data.rows {
        let mut fields = Vec::new();
        for (column, value) in data.columns.iter().zip(row) {
            let value = match value {
                Scalar::Null => "unknown".to_owned(),
                Scalar::Boolean(value) => value.to_string(),
                Scalar::Integer(value) => value.to_string(),
                Scalar::Number(value) => value.to_string(),
                Scalar::Text(value) => line(&Policy::ON.text(value), 200),
            };
            fields.push(format!("{}: {value}", column.name));
        }
        let _ = writeln!(shown, "- {}", fields.join(" | "));
    }
    if data.truncated {
        shown.push_str("More rows match than are shown; narrow the period.\n");
    }
    if shown.is_empty() {
        shown.push_str("No rows match in that period.\n");
    }
    shown
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_time_breakdown_compiles_through_the_typed_builder() {
        let reader = Reader::new(120, "node".to_owned());
        for group in [Group::Agent, Group::Project, Group::Day, Group::Program] {
            builder::compile(&time_request(&reader, QueryScope::default(), group)).unwrap();
        }
    }
}
