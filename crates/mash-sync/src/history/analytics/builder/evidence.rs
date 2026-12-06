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
    let mut query = compiler::base(request, grain)?;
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
    for measure in &compiled.measures {
        if evidence.measures.is_empty() || evidence.measures.contains(&measure.metadata.alias) {
            eligible = eligible.add(measure.eligible.clone());
        }
    }
    query.cond_where(eligible);
    if request.having.is_some() || request.limit.is_some() {
        let mut groups = Query::select()
            .expr(Expr::cust("1"))
            .from_subquery(compiled.query.clone(), "matching_groups")
            .to_owned();
        for column in &compiled.dimensions {
            groups.and_where(Expr::cust_with_exprs(
                "$1 IS NOT DISTINCT FROM $2",
                [
                    Expr::col(("matching_groups", column.alias.clone())),
                    column.expression.clone(),
                ],
            ));
        }
        query.and_where(Expr::exists(groups));
    }
    let activity = match grain {
        Grain::Chats | Grain::Turns => fields::expression("updated_at", grain)?,
        Grain::Messages => fields::expression("created_at", grain)?,
        Grain::Sessions => fields::expression("ended_at", grain)?,
        Grain::ToolCalls => {
            query.join_as(
                JoinType::LeftJoin,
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
    };
    query
        .column(("c", "source_id"))
        .expr_as(Expr::col(("c", "id")), "chat_id")
        .expr_as(Func::count(Expr::cust("*")), "units")
        .expr_as(Func::max(activity), "last_activity")
        .group_by_col(("c", "source_id"))
        .group_by_col(("c", "id"))
        .order_by_with_nulls("last_activity", Order::Desc, NullOrdering::Last)
        .order_by(("c", "source_id"), Order::Asc)
        .order_by(("c", "id"), Order::Asc)
        .limit(u64::from(evidence.limit));
    Ok(Query::select()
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
        .to_owned())
}
