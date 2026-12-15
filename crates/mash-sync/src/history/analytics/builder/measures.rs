use super::{
    Aggregate, AggregateOp, FieldKind, Grain, Measure, ResolvedMeasure, catalog, fields, filters,
};
use crate::AppError;
use sea_query::{Cond, Condition, Expr, ExprTrait, Func, FunctionCall, IntoCondition};

pub(super) struct Compiled {
    pub metadata: ResolvedMeasure,
    pub expression: Expr,
    pub eligible: Condition,
    pub population: Condition,
    pub kind: FieldKind,
}

pub(super) fn definition(name: &str) -> Result<super::MeasureDefinition, AppError> {
    catalog::definitions()
        .into_iter()
        .find(|measure| measure.name == name)
        .ok_or_else(|| {
            AppError::usage(format!(
                "unknown measure {name:?}; available measures: {}",
                catalog::definitions()
                    .iter()
                    .map(|measure| measure.name.as_str())
                    .collect::<Vec<_>>()
                    .join(", ")
            ))
        })
}

/// Dated user-role messages with dialogue: prompts, or automated messages.
fn user_dialogue() -> Condition {
    Cond::all()
        .add(Expr::col(("r", "role")).eq("user"))
        .add(Expr::col(("r", "has_dialogue")))
        .add(Expr::col(("r", "created_at")).is_not_null())
}

/// Rows of a chat's latest annotation while it is current.
fn current_annotation() -> Condition {
    Cond::all()
        .add(Expr::col(("r", "latest")))
        .add(Expr::col(("r", "state")).eq("current"))
}

pub(super) fn all() -> Condition {
    Expr::cust("TRUE").into_condition()
}

pub(super) fn named(measure: &Measure, grain: Grain) -> Result<Compiled, AppError> {
    let definition = definition(&measure.name)?;
    let mut eligible = match measure.name.as_str() {
        "prompts" => user_dialogue().add(Expr::col(("r", "origin")).eq("person")),
        "automated_messages" => user_dialogue().add(Expr::col(("r", "origin")).ne("person")),
        "responses" | "model_messages" | "response_characters_mean" => Cond::all()
            .add(Expr::col(("r", "role")).eq("assistant"))
            .add(Expr::col(("r", "has_dialogue"))),
        "timed_turns" | "turn_duration_mean_seconds" | "turn_duration_p95_seconds" => {
            fields::valid_turn()
        }
        "measured_tool_calls" | "tool_duration_mean_ms" | "tool_duration_p95_ms" => {
            fields::measured_tool()
        }
        "annotated_chats" => current_annotation(),
        "friction_moments" => current_annotation().add(Expr::col(("r", "facet")).eq("friction")),
        "choices_made" => current_annotation().add(Expr::col(("r", "facet")).eq("choice")),
        "shell_runs" => Expr::col(("r", "program_status"))
            .is_not_null()
            .into_condition(),
        "failed_runs" => Cond::all()
            .add(Expr::col(("r", "exit_status")).is_not_null())
            .add(Expr::col(("r", "exit_status")).ne(0)),
        "busy_minutes" => Expr::col(("r", "busy_minutes"))
            .is_not_null()
            .into_condition(),
        _ => all(),
    };
    if let Some(filter) = &measure.filter {
        eligible = eligible.add(row_filter(filter, grain)?);
    }
    let (expression, kind) = match measure.name.as_str() {
        "response_characters_mean" => (
            mean(fields::expression("dialogue_characters", grain)?, &eligible),
            FieldKind::Number,
        ),
        "turn_duration_mean_seconds" => (
            mean(fields::expression("duration_seconds", grain)?, &eligible),
            FieldKind::Number,
        ),
        "tool_duration_mean_ms" => (
            mean(fields::expression("duration_ms", grain)?, &eligible),
            FieldKind::Number,
        ),
        "active_minutes" | "busy_minutes" => {
            let field = if measure.name == "active_minutes" {
                "elapsed_minutes"
            } else {
                "busy_minutes"
            };
            (
                Func::cast_as(
                    Func::sum(fields::expression(field, grain)?).filter(eligible.clone()),
                    "double precision",
                )
                .into(),
                FieldKind::Number,
            )
        }
        "session_duration_mean_minutes" => (
            mean(fields::expression("elapsed_minutes", grain)?, &eligible),
            FieldKind::Number,
        ),
        "turn_duration_p95_seconds" | "tool_duration_p95_ms" | "session_duration_p95_minutes" => {
            let field = match grain {
                Grain::Turns => "duration_seconds",
                Grain::ToolCalls => "duration_ms",
                _ => "elapsed_minutes",
            };
            (
                percentile(fields::expression(field, grain)?, 0.95, &eligible),
                FieldKind::Number,
            )
        }
        _ => (
            Func::count(Expr::cust("*")).filter(eligible.clone()).into(),
            FieldKind::Integer,
        ),
    };
    Ok(Compiled {
        metadata: ResolvedMeasure {
            name: Some(measure.name.clone()),
            alias: measure
                .alias
                .clone()
                .unwrap_or_else(|| measure.name.clone()),
            unit: definition.unit,
            description: definition.description,
        },
        expression,
        population: eligible.clone(),
        eligible,
        kind,
    })
}

fn mean(value: Expr, eligible: &Condition) -> Expr {
    Func::cast_as(
        Func::avg(value).filter(eligible.clone()),
        "double precision",
    )
    .into()
}

fn percentile(value: Expr, fraction: f64, eligible: &Condition) -> Expr {
    Expr::cust_with_exprs(
        "percentile_cont($1) WITHIN GROUP (ORDER BY $2) FILTER (WHERE $3)",
        [Expr::val(fraction), value, eligible.clone().into()],
    )
}

pub(super) fn generic(aggregate: &Aggregate, grain: Grain) -> Result<Compiled, AppError> {
    let field = aggregate
        .field
        .as_ref()
        .map(|name| fields::definition(name, grain))
        .transpose()?;
    validate_aggregate(aggregate, field.as_ref())?;
    let value = aggregate
        .field
        .as_deref()
        .map(|name| fields::expression(name, grain))
        .transpose()?
        .unwrap_or_else(|| Expr::cust("*"));
    compile_aggregate(aggregate, grain, field, value)
}

fn validate_aggregate(
    aggregate: &Aggregate,
    field: Option<&super::FieldDefinition>,
) -> Result<(), AppError> {
    if aggregate.op != AggregateOp::Count && field.is_none() {
        return Err(AppError::usage("this aggregate requires a field"));
    }
    if matches!(aggregate.op, AggregateOp::Min | AggregateOp::Max)
        && field
            .as_ref()
            .is_some_and(|field| field.kind == FieldKind::Boolean)
    {
        return Err(AppError::usage(
            "minimum and maximum require numeric, text or timestamp fields",
        ));
    }
    if matches!(
        aggregate.op,
        AggregateOp::Sum | AggregateOp::Mean | AggregateOp::Percentile
    ) && field
        .as_ref()
        .is_some_and(|field| !matches!(field.kind, FieldKind::Integer | FieldKind::Number))
    {
        return Err(AppError::usage(
            "sum, mean and percentile require a numeric field",
        ));
    }
    if aggregate.op == AggregateOp::Percentile
        && !aggregate
            .percentile
            .is_some_and(|fraction| fraction.is_finite() && (0.0..=1.0).contains(&fraction))
    {
        return Err(AppError::usage(
            "percentile requires a finite fraction between zero and one",
        ));
    }
    if aggregate.op != AggregateOp::Percentile && aggregate.percentile.is_some() {
        return Err(AppError::usage(
            "percentile is only valid for a percentile aggregate",
        ));
    }
    Ok(())
}

fn compile_aggregate(
    aggregate: &Aggregate,
    grain: Grain,
    field: Option<super::FieldDefinition>,
    value: Expr,
) -> Result<Compiled, AppError> {
    let population = aggregate
        .filter
        .as_ref()
        .map(|filter| row_filter(filter, grain))
        .transpose()?
        .unwrap_or_else(all);
    let eligible = if field.is_some() {
        value.clone().is_not_null().into_condition()
    } else {
        all()
    }
    .add(population.clone());
    let expression = if aggregate.op == AggregateOp::Percentile {
        percentile(value, aggregate.percentile.unwrap_or(0.5), &eligible)
    } else {
        let function: FunctionCall = match aggregate.op {
            AggregateOp::Count => Func::count(value),
            AggregateOp::CountDistinct => Func::count_distinct(qualified_identity(
                aggregate.field.as_deref().unwrap_or_default(),
                grain,
                value,
            )),
            AggregateOp::Sum => Func::sum(value),
            AggregateOp::Mean => Func::avg(value),
            AggregateOp::Min => Func::min(value),
            AggregateOp::Max => Func::max(value),
            AggregateOp::Percentile => {
                return Err(AppError::internal(
                    "percentile was handled before ordinary aggregate construction",
                ));
            }
        };
        function.filter(eligible.clone()).into()
    };
    let kind = match aggregate.op {
        AggregateOp::Count | AggregateOp::CountDistinct => FieldKind::Integer,
        AggregateOp::Mean | AggregateOp::Percentile | AggregateOp::Sum => FieldKind::Number,
        _ => field.as_ref().map_or(FieldKind::Number, |field| field.kind),
    };
    let unit = if matches!(
        aggregate.op,
        AggregateOp::Count | AggregateOp::CountDistinct
    ) {
        "rows".into()
    } else {
        field.map_or_else(|| "rows".into(), |field| field.unit)
    };
    Ok(Compiled {
        metadata: ResolvedMeasure {
            name: None,
            alias: aggregate.alias.clone(),
            unit,
            description: format!(
                "{:?} over {}",
                aggregate.op,
                aggregate.field.as_deref().unwrap_or("selected rows")
            ),
        },
        expression,
        eligible,
        population,
        kind,
    })
}

fn qualified_identity(name: &str, grain: Grain, value: Expr) -> Expr {
    match name {
        "chat_id" | "message_id" | "tool_id" => Expr::tuple([Expr::col(("r", "source_id")), value]),
        "turn_id" | "session_number" => Expr::tuple([
            Expr::col(("r", "source_id")),
            Expr::col((
                "r",
                if grain == Grain::Chats {
                    "id"
                } else {
                    "chat_id"
                },
            )),
            value,
        ]),
        _ => value,
    }
}

pub(super) fn row_filter(filter: &super::Filter, grain: Grain) -> Result<Condition, AppError> {
    filters::compile(filter, &|name| {
        Ok((
            fields::expression(name, grain)?,
            fields::definition(name, grain)?.kind,
        ))
    })
}
