//! Measures use the existing scoped analytical reader.
use super::{Context, Reader, line, parse, read_error};
use axum::{
    Json,
    extract::{Extension, State},
};
use mash_model::redaction::Policy;
use mash_protocol::analytics::{
    Limits, Query, QueryScope, ResultSet, Scalar,
    builder::{self, Dimension, Grain},
    evidence,
};
use std::{collections::BTreeMap, fmt::Write as _};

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
