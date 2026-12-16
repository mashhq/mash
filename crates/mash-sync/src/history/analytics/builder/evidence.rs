use super::{Grain, Request, compiler, fields, measures};
use crate::AppError;
use sea_query::{
    Cond, Expr, ExprTrait, Func, JoinType, NullOrdering, Order, Query, SelectStatement,
};

pub(super) fn compile(
    request: &Request,
    grain: Grain,
    compiled: &compiler::Compiled,
) -> Result<SelectStatement, AppError> {
    let evidence = request
        .evidence
        .as_ref()
        .ok_or_else(|| AppError::internal("evidence compilation requires evidence settings"))?;
    let mut query = base(request, grain)?;
    let mut eligible = Cond::any();
    if compiled.measures.is_empty() {
        eligible = eligible.add(measures::all());
    }
    for name in &evidence.measures {
        if !compiled
            .measures
            .iter()
            .any(|measure| measure.metadata.alias == *name)
        {
            return Err(AppError::usage(format!(
                "evidence measure {name:?} must name a requested measure alias"
            )));
        }
    }
    let selected = compiled
        .measures
        .iter()
        .filter(|measure| {
            evidence.measures.is_empty() || evidence.measures.contains(&measure.metadata.alias)
        })
        .collect::<Vec<_>>();
    for measure in &selected {
        eligible = eligible.add(measure.eligible.clone());
    }
    query.cond_where(eligible);
    if request.having.is_some() || request.limit.is_some() {
        query.and_where(matching_rows(request, grain, compiled)?);
    }
    let activity = activity(&mut query, grain, &selected)?;
    let chat_id = if grain == Grain::Chats {
        "id"
    } else {
        "chat_id"
    };
    query
        .column(("r", "source_id"))
        .expr_as(Expr::col(("r", chat_id)), "chat_id")
        .expr_as(Func::count(Expr::cust("*")), "units")
        .expr_as(Func::max(activity), "last_activity")
        .group_by_col(("r", "source_id"))
        .group_by_col(("r", chat_id))
        .order_by_with_nulls("last_activity", Order::Desc, NullOrdering::Last)
        .order_by(("r", "source_id"), Order::Asc)
        .order_by(("r", chat_id), Order::Asc)
        .limit(u64::from(evidence.limit));
    Ok(with_chat_metadata(query))
}

fn base(request: &Request, grain: Grain) -> Result<SelectStatement, AppError> {
    // Chat metadata is fetched after the bounded conversation aggregation whenever
    // eligibility and selected groups do not require it earlier.
    let needs_metadata = request.filter.is_some()
        || request
            .measures
            .iter()
            .any(|measure| measure.filter.is_some())
        || request
            .aggregates
            .iter()
            .any(|aggregate| aggregate.filter.is_some())
        || request.having.is_some()
        || request.limit.is_some();
    if needs_metadata {
        compiler::base(request, grain)
    } else {
        Ok(Query::select()
            .from_as(compiler::table(grain), "r")
            .to_owned())
    }
}

fn matching_rows(
    request: &Request,
    grain: Grain,
    compiled: &compiler::Compiled,
) -> Result<Expr, AppError> {
    let mut selected = compiled.query.clone();
    let mut columns = compiled.dimensions.clone();
    if compiled.measures.is_empty() {
        let mut rows = request.clone();
        let row_id = match grain {
            Grain::Chats | Grain::Annotations => "chat_id",
            Grain::ChatTopics => "topic_id",
            Grain::ChatSubjects => "subject_id",
            Grain::Messages => "message_id",
            Grain::Turns => "turn_id",
            Grain::ToolCalls => "tool_id",
            Grain::Sessions => "session_number",
            Grain::AnnotationFacts => "ordinal",
        };
        for field in ["source_id", "chat_id", row_id] {
            if !rows.select.iter().any(|selected| selected == field) {
                rows.select.push(field.into());
            }
            columns.push(super::dimensions::field(field, grain)?);
        }
        selected = compiler::compile(&rows, grain, rows.limit)?.query;
    }
    let mut groups = Query::select()
        .expr(Expr::cust("1"))
        .from_subquery(selected, "matching_groups")
        .to_owned();
    for column in columns {
        groups.and_where(Expr::cust_with_exprs(
            "$1 IS NOT DISTINCT FROM $2",
            [
                Expr::col(("matching_groups", column.alias)),
                column.expression,
            ],
        ));
    }
    Ok(Expr::exists(groups))
}

fn activity(
    query: &mut SelectStatement,
    grain: Grain,
    selected: &[&measures::Compiled],
) -> Result<Expr, AppError> {
    Ok(match grain {
        Grain::Chats | Grain::Turns | Grain::ChatTopics | Grain::ChatSubjects => {
            Expr::col(("c", "updated_at"))
        }
        Grain::Messages => fields::expression("created_at", grain)?,
        Grain::Sessions => fields::expression("ended_at", grain)?,
        Grain::Annotations | Grain::AnnotationFacts => fields::expression("written_at", grain)?,
        Grain::ToolCalls => {
            // Measured durations originate from a selected endpoint message in
            // tools.sql. Missing-duration evidence still needs the outer join.
            let measured_only = !selected.is_empty()
                && selected.iter().all(|measure| {
                    matches!(
                        measure.metadata.name.as_deref(),
                        Some(
                            "measured_tool_calls"
                                | "tool_duration_mean_ms"
                                | "tool_duration_p95_ms"
                        )
                    )
                });
            query.join_as(
                if measured_only {
                    JoinType::InnerJoin
                } else {
                    JoinType::LeftJoin
                },
                "messages",
                "duration_message",
                Cond::all()
                    .add(Expr::col(("duration_message", "source_id")).equals(("r", "source_id")))
                    .add(
                        Expr::col(("duration_message", "id")).equals(("r", "duration_message_id")),
                    ),
            );
            Expr::col(("duration_message", "created_at"))
        }
    })
}

fn with_chat_metadata(query: SelectStatement) -> SelectStatement {
    Query::select()
        .column(("c", "source_id"))
        .expr_as(Expr::col(("c", "id")), "chat_id")
        .expr_as(Expr::col(("c", "node")), "node_id")
        .columns([
            ("c", "title"),
            ("c", "agent"),
            ("c", "project"),
            ("e", "units"),
            ("e", "last_activity"),
        ])
        .from_subquery(query, "e")
        .join_as(
            JoinType::InnerJoin,
            "chats",
            "c",
            Cond::all()
                .add(Expr::col(("c", "source_id")).equals(("e", "source_id")))
                .add(Expr::col(("c", "id")).equals(("e", "chat_id"))),
        )
        .order_by_with_nulls(("e", "last_activity"), Order::Desc, NullOrdering::Last)
        .order_by(("c", "source_id"), Order::Asc)
        .order_by(("c", "id"), Order::Asc)
        .to_owned()
}
