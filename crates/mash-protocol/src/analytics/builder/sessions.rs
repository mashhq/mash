//! Inactivity sessions: the stored ones, or those of another idle time
//! computed from the selected dated messages.
//!
//! A session is a run of one chat's dated messages with no gap longer than the
//! idle time. At the default idle time the sessions stored with each chat
//! answer (the `sessions` relation): each belongs to the period its start
//! falls in, whole. Another idle time sessionizes only the selected messages
//! at query time, so its sessions are clipped to the window. The run is the same whatever order equal timestamps take, so the
//! messages are ordered by time alone, under two integer keys standing for the
//! source and the chat. Every request joins `activity_sessions` to `chats` on
//! source and chat, so a key exists for each chat that can reach an answer.
//! One pass marks the first message of each session and the last of each chat;
//! spans and message counts are then read from those few rows. Only messages
//! are sorted, in rows of two keys and a time.
use super::fields;
use sea_query::OverStatement;
use sea_query::{
    CommonTableExpression, Cond, Expr, ExprTrait, Frame, FrameType, Func, JoinType, Order, Query,
    SelectExprTrait, SelectStatement, WindowStatement, WithClause,
};

fn cte(name: &'static str, query: SelectStatement) -> CommonTableExpression {
    CommonTableExpression::new()
        .table_name(name)
        .query(query)
        .to_owned()
}

/// One integer for each distinct value of a `chats` column.
fn keys(column: &'static str, value: &'static str, key: &'static str) -> SelectStatement {
    Query::select()
        .column(value)
        .expr(
            Func::cust("row_number")
                .over(WindowStatement::new())
                .alias(key),
        )
        .from_subquery(
            Query::select()
                .distinct()
                .expr_as(Expr::col(column), value)
                .from("chats")
                .take(),
            "d",
        )
        .to_owned()
}

/// One chat's dated messages in time order.
fn events() -> WindowStatement {
    WindowStatement::partition_by(("k", "chat_key"))
        .partition_by(("s", "source_key"))
        .order_by(("m", "created_at"), Order::Asc)
        .take()
}

/// One chat's session starts and last message, in the order of `events`.
fn edges() -> WindowStatement {
    WindowStatement::partition_by("chat_key")
        .partition_by("source_key")
        .order_by("position", Order::Asc)
        .take()
}

fn following(column: &'static str, alias: &'static str) -> sea_query::SelectExpr {
    Func::cust("lead")
        .arg(Expr::col(column))
        .over(edges())
        .alias(alias)
}

/// A span no gap that ends a session can be under, as an interval literal.
///
/// The idle test divides exact numeric seconds by 60 and compares the quotient
/// as a double, each step within 1e-15 of the true ratio. A gap that passes
/// it is therefore at least the idle time less one part in a billion and two
/// microseconds. Comparing intervals first spares the numeric arithmetic for
/// the many gaps of a few seconds, and leaves the decision to the idle test.
fn idle_floor(idle_minutes: f64) -> String {
    let microseconds = (idle_minutes * 60e6 * (1.0 - 1e-9)).floor() - 2.0;
    // Doubles hold every whole microsecond up to this bound exactly.
    format!("{:.0} microseconds", microseconds.clamp(0.0, 9e15))
}

/// Whether a message begins a session: the first of its chat, or one that
/// follows a gap longer than the idle time.
fn starts(idle_minutes: f64) -> Cond {
    let gap = || Expr::col("created_at").sub(Expr::col("previous_at"));
    Cond::any().add(Expr::col("previous_at").is_null()).add(
        Cond::all()
            .add(gap().gte(Expr::val(idle_floor(idle_minutes)).cast_as("interval")))
            .add(fields::epoch(gap()).div(60).gt(idle_minutes)),
    )
}

/// Each dated message with its neighbours' times and its place in its chat.
fn ordered() -> SelectStatement {
    Query::select()
        .columns([("s", "source_key"), ("k", "chat_key"), ("m", "created_at")])
        .expr(
            Func::cust("lag")
                .arg(Expr::col(("m", "created_at")))
                .over(events())
                .alias("previous_at"),
        )
        .expr(
            Func::cust("lead")
                .arg(Expr::col(("m", "created_at")))
                .over(events())
                .alias("next_at"),
        )
        .expr(Func::cust("row_number").over(events()).alias("position"))
        .from_as("messages", "m")
        .join_as(
            JoinType::InnerJoin,
            "session_sources",
            "s",
            Expr::col(("s", "source_id")).equals(("m", "source_id")),
        )
        .join_as(
            JoinType::InnerJoin,
            "session_chats",
            "k",
            Expr::col(("k", "chat_id")).equals(("m", "chat_id")),
        )
        .and_where(Expr::col(("m", "created_at")).is_not_null())
        .to_owned()
}

/// The first message of each session and the last message of each chat.
fn boundaries(idle_minutes: f64) -> SelectStatement {
    Query::select()
        .column(sea_query::Asterisk)
        .expr_as(
            Func::cast_as(Expr::case(starts(idle_minutes), 1).finally(0), "integer"),
            "starts_session",
        )
        .from("session_ordered")
        .cond_where(
            Cond::any()
                .add(starts(idle_minutes))
                .add(Expr::col("next_at").is_null()),
        )
        .to_owned()
}

/// Each of those rows with its session's number and the row after it.
fn numbered() -> SelectStatement {
    Query::select()
        .column(sea_query::Asterisk)
        .expr(
            Func::sum(Expr::col("starts_session"))
                .over(
                    edges()
                        .frame_start(FrameType::Rows, Frame::UnboundedPreceding)
                        .take(),
                )
                .alias("session_number"),
        )
        .expr(following("starts_session", "following_starts"))
        .expr(following("created_at", "following_at"))
        .expr(following("previous_at", "following_previous_at"))
        .expr(following("position", "following_position"))
        .from("session_boundaries")
        .to_owned()
}

/// One row for each session. The row after its start is the next session's
/// start, whose predecessor ended this one, or else the chat's last message.
/// A start with no row after it is itself that last message.
fn spans() -> SelectStatement {
    let alone = || Expr::col("following_starts").is_null();
    let succeeded = || Expr::col("following_starts").ne(0);
    let distance = || Expr::col("following_position").sub(Expr::col("position"));
    Query::select()
        .columns(["source_key", "chat_key", "session_number"])
        .expr_as(Expr::col("created_at"), "started_at")
        .expr_as(
            Expr::case(alone(), Expr::col("created_at"))
                .case(succeeded(), Expr::col("following_previous_at"))
                .finally(Expr::col("following_at")),
            "ended_at",
        )
        .expr_as(
            Expr::case(alone(), 1)
                .case(succeeded(), distance())
                .finally(distance().add(1)),
            "message_count",
        )
        .from("session_numbered")
        .and_where(Expr::col("starts_session").ne(0))
        .to_owned()
}

/// The idle time whose sessions are stored with each chat.
pub(super) const STORED_IDLE_MINUTES: f64 = 30.0;

/// Whether a request with this idle time reads the stored sessions.
pub(super) fn stored(idle_minutes: f64) -> bool {
    // The default is given exactly or not at all.
    idle_minutes.to_bits() == STORED_IDLE_MINUTES.to_bits()
}

/// The stored sessions, in the columns the query-time ones have.
fn stored_sessions() -> SelectStatement {
    Query::select()
        .columns([
            "source_id",
            "chat_id",
            "session_number",
            "started_at",
            "ended_at",
        ])
        // As the query-time sessions measure it, to the same digits.
        .expr_as(
            fields::epoch(Expr::col("ended_at").sub(Expr::col("started_at"))).div(60),
            "elapsed_minutes",
        )
        .expr_as(Expr::col("messages"), "message_count")
        .expr_as(Expr::col("busy_ms").div(60_000.0), "busy_minutes")
        .expr_as(Expr::col("turns"), "session_turns")
        .expr_as(Expr::col("tool_calls"), "session_tool_calls")
        .from("sessions")
        .to_owned()
}

/// The sessions under their source and chat identities.
fn sessions() -> SelectStatement {
    let elapsed =
        fields::epoch(Expr::col(("p", "ended_at")).sub(Expr::col(("p", "started_at")))).div(60);
    Query::select()
        .columns([("s", "source_id"), ("k", "chat_id")])
        .columns([
            ("p", "session_number"),
            ("p", "started_at"),
            ("p", "ended_at"),
        ])
        .expr_as(elapsed, "elapsed_minutes")
        .column(("p", "message_count"))
        // Stored with each chat only: unknown at another idle time.
        .expr_as(Expr::cust("NULL::numeric"), "busy_minutes")
        .expr_as(Expr::cust("NULL::bigint"), "session_turns")
        .expr_as(Expr::cust("NULL::bigint"), "session_tool_calls")
        .from_as("session_spans", "p")
        .join_as(
            JoinType::InnerJoin,
            "session_sources",
            "s",
            Expr::col(("s", "source_key")).equals(("p", "source_key")),
        )
        .join_as(
            JoinType::InnerJoin,
            "session_chats",
            "k",
            Expr::col(("k", "chat_key")).equals(("p", "chat_key")),
        )
        .to_owned()
}

pub(super) fn with(idle_minutes: f64) -> WithClause {
    if stored(idle_minutes) {
        return WithClause::new()
            .cte(cte("activity_sessions", stored_sessions()))
            .to_owned();
    }
    WithClause::new()
        .cte(cte(
            "session_sources",
            keys("source_id", "source_id", "source_key"),
        ))
        .cte(cte("session_chats", keys("id", "chat_id", "chat_key")))
        .cte(cte("session_ordered", ordered()))
        .cte(cte("session_boundaries", boundaries(idle_minutes)))
        .cte(cte("session_numbered", numbered()))
        .cte(cte("session_spans", spans()))
        .cte(cte("activity_sessions", sessions()))
        .to_owned()
}

#[cfg(test)]
mod tests {
    use super::idle_floor;

    #[test]
    fn analytics_builder_session_idle_floor_stays_under_every_gap_the_idle_test_passes() {
        assert_eq!(idle_floor(30.0), "1799999996 microseconds");
        // A 115 ms idle time: the 115 ms gap the exact test decides is kept.
        assert_eq!(
            idle_floor(0.001_916_666_666_666_666_6),
            "114997 microseconds"
        );
        assert_eq!(idle_floor(1e-9), "0 microseconds");
        assert_eq!(idle_floor(1e300), "9000000000000000 microseconds");
    }
}
