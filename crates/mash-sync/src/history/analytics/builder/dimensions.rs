use super::{ComputedDimension, Dimension, FieldKind, Grain, TimeBucket, fields};
use crate::AppError;
use sea_query::{Expr, ExprTrait, Func};

#[derive(Clone)]
pub(super) struct Column {
    pub alias: String,
    pub expression: Expr,
    pub kind: FieldKind,
}

pub(super) fn compile(dimensions: &[Dimension], grain: Grain) -> Result<Vec<Column>, AppError> {
    let mut columns = Vec::new();
    for dimension in dimensions {
        match dimension {
            Dimension::Field(name) => {
                if name == "chat_id"
                    && !dimensions.iter().any(|dimension| matches!(dimension, Dimension::Field(field) if field == "source_id"))
                    && !columns
                        .iter()
                        .any(|column: &Column| column.alias == "source_id")
                {
                    columns.push(field("source_id", grain)?);
                }
                columns.push(field(name, grain)?);
            }
            Dimension::Computed(ComputedDimension::Time {
                field,
                bucket,
                timezone,
                alias,
            }) => {
                if fields::definition(field, grain)?.kind != FieldKind::Timestamp {
                    return Err(AppError::usage("time buckets require a timestamp field"));
                }
                if timezone.is_empty()
                    || timezone.len() > 128
                    || !timezone.bytes().all(|byte| {
                        byte.is_ascii_alphanumeric() || matches!(byte, b'/' | b'_' | b'+' | b'-')
                    })
                {
                    return Err(AppError::usage(
                        "time bucket timezone must name an IANA time zone, such as UTC or Europe/Berlin",
                    ));
                }
                // The bundled zone list answers before the database is asked.
                if !jiff::tz::db()
                    .get(timezone)
                    .is_ok_and(|zone| !zone.is_unknown())
                {
                    return Err(AppError::usage(format!(
                        "unknown time zone {timezone:?}; name an IANA time zone, such as UTC or Europe/Berlin"
                    )));
                }
                let local = Func::cust("timezone").args([
                    Expr::val(timezone.clone()),
                    fields::expression(field, grain)?,
                ]);
                let bucket = match bucket {
                    TimeBucket::Day => "day",
                    TimeBucket::Week => "week",
                    TimeBucket::Month => "month",
                };
                let truncated = Func::cust("date_trunc").args([Expr::val(bucket), local.into()]);
                let expression = Func::cust("to_char")
                    .args([truncated.into(), Expr::val("YYYY-MM-DD")])
                    .into();
                columns.push(Column {
                    alias: alias.clone(),
                    expression,
                    kind: FieldKind::Text,
                });
            }
            Dimension::Computed(ComputedDimension::Duration {
                field,
                boundaries,
                alias,
            }) => {
                let definition = fields::definition(field, grain)?;
                if !matches!(
                    definition.unit.as_str(),
                    "seconds" | "minutes" | "milliseconds"
                ) || boundaries.len() < 2
                    || boundaries.len() > 32
                    || boundaries[0] != 0
                    || boundaries.windows(2).any(|pair| pair[0] >= pair[1])
                {
                    return Err(AppError::usage(
                        "duration buckets require a duration field and 2–32 strictly increasing integer boundaries starting at zero",
                    ));
                }
                let expression = fields::expression(field, grain)?;
                let mut start = Expr::case(expression.clone().is_null(), Expr::cust("NULL"));
                let mut end = Expr::case(expression.clone().is_null(), Expr::cust("NULL"));
                for pair in boundaries.windows(2) {
                    start = start.case(expression.clone().lt(pair[1]), pair[0]);
                    end = end.case(expression.clone().lt(pair[1]), pair[1]);
                }
                let last = boundaries[boundaries.len() - 1];
                columns.push(Column {
                    alias: format!("{alias}_start"),
                    expression: Func::cast_as(start.finally(last), "integer").into(),
                    kind: FieldKind::Integer,
                });
                columns.push(Column {
                    alias: format!("{alias}_end"),
                    expression: Func::cast_as(end.finally(Expr::cust("NULL")), "integer").into(),
                    kind: FieldKind::Integer,
                });
            }
        }
    }
    Ok(columns)
}

pub(super) fn field(name: &str, grain: Grain) -> Result<Column, AppError> {
    Ok(Column {
        alias: name.into(),
        expression: fields::expression(name, grain)?,
        kind: fields::definition(name, grain)?.kind,
    })
}
