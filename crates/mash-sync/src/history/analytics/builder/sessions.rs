use super::fields;
use sea_query::OverStatement;
use sea_query::{
    CommonTableExpression, Expr, ExprTrait, Frame, FrameType, Func, Order, Query, SelectExprTrait,
    SelectStatement, WindowStatement, WithClause,
};

fn window() -> WindowStatement {
    WindowStatement::partition_by("source_id")
        .partition_by("chat_id")
        .order_by("created_at", Order::Asc)
        .order_by("ordinal", Order::Asc)
        .order_by("id", Order::Asc)
        .take()
}

fn cte(name: &'static str, query: SelectStatement) -> CommonTableExpression {
    CommonTableExpression::new()
        .table_name(name)
        .query(query)
        .to_owned()
}

pub(super) fn with(idle_minutes: f64) -> WithClause {
    let ordered = Query::select()
        .columns(["source_id", "chat_id", "id", "ordinal", "created_at"])
        .expr(
            Func::cust("lag")
                .arg(Expr::col("created_at"))
                .over(window())
                .alias("previous_at"),
        )
        .from("messages")
        .and_where(Expr::col("created_at").is_not_null())
        .to_owned();
    let starts = Expr::case(
        Expr::col("previous_at").is_null().or(fields::epoch(
            Expr::col("created_at").sub(Expr::col("previous_at")),
        )
        .div(60)
        .gt(idle_minutes)),
        1,
    )
    .finally(0);
    let boundaries = Query::select()
        .column(sea_query::Asterisk)
        .expr_as(Func::cast_as(starts, "integer"), "starts_session")
        .from("session_ordered")
        .to_owned();
    let numbered = Query::select()
        .column(sea_query::Asterisk)
        .expr(
            Func::sum(Expr::col("starts_session"))
                .over(
                    window()
                        .frame_start(FrameType::Rows, Frame::UnboundedPreceding)
                        .take(),
                )
                .alias("session_number"),
        )
        .from("session_boundaries")
        .to_owned();
    let elapsed = fields::epoch(
        Expr::from(Func::max(Expr::col("created_at"))).sub(Func::min(Expr::col("created_at"))),
    )
    .div(60);
    let spans = Query::select()
        .columns(["source_id", "chat_id", "session_number"])
        .expr_as(Func::min(Expr::col("created_at")), "started_at")
        .expr_as(Func::max(Expr::col("created_at")), "ended_at")
        .expr_as(elapsed, "elapsed_minutes")
        .expr_as(Func::count(Expr::cust("*")), "message_count")
        .from("session_numbered")
        .group_by_columns(["source_id", "chat_id", "session_number"])
        .to_owned();
    WithClause::new()
        .cte(cte("session_ordered", ordered))
        .cte(cte("session_boundaries", boundaries))
        .cte(cte("session_numbered", numbered))
        .cte(cte("activity_sessions", spans))
        .to_owned()
}
