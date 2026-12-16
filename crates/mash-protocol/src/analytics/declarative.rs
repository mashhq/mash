use super::{Limits, Query, Scalar};
use crate::{
    AppError,
    history_query::{GroupBy, Order, Request, Target},
};
use std::{collections::BTreeMap, time::Duration};

/// Translate the agent's typed vocabulary to the scoped analytical engine.
/// Every SQL identifier comes from a fixed match and values stay parameters.
#[expect(
    clippy::too_many_lines,
    reason = "the typed SQL compiler keeps projection, predicates and their bound values together"
)]
pub fn compile(request: &Request, timeout: Duration) -> Result<Query, AppError> {
    let relation = match request.target {
        Target::Chats => {
            "(SELECT id,agent AS provider,title,project,repository,(extract(epoch FROM started_at)*1000)::bigint AS created_at,(extract(epoch FROM updated_at)*1000)::bigint AS updated_at FROM chats)"
        }
        Target::Messages => {
            "(SELECT m.id,m.chat_id,m.turn_id,c.agent AS provider,m.role,m.ordinal,(extract(epoch FROM m.created_at)*1000)::bigint AS created_at,m.content FROM messages m JOIN chats c ON c.source_id=m.source_id AND c.id=m.chat_id)"
        }
        Target::Turns => {
            "(SELECT t.id,t.chat_id,c.agent AS provider,t.revision,t.boundary,t.closed,(extract(epoch FROM t.created_at)*1000)::bigint AS created_at,(extract(epoch FROM t.updated_at)*1000)::bigint AS updated_at FROM turns t JOIN chats c ON c.source_id=t.source_id AND c.id=t.chat_id)"
        }
    };
    let mut clauses = Vec::new();
    let mut parameters = BTreeMap::new();
    if let Some(provider) = request.filter.provider {
        clauses.push("provider=$provider");
        parameters.insert("provider".into(), Scalar::Text(provider.as_str().into()));
    }
    if let Some(chat) = &request.filter.chat {
        clauses.push(if matches!(request.target, Target::Chats) {
            "id=$chat"
        } else {
            "chat_id=$chat"
        });
        parameters.insert("chat".into(), Scalar::Text(chat.clone()));
    }
    if let Some(role) = &request.filter.role {
        if !matches!(request.target, Target::Messages) {
            return Err(AppError::usage("role filters apply only to messages"));
        }
        clauses.push("role=$role");
        parameters.insert("role".into(), Scalar::Text(role.as_str().into()));
    }
    if let Some(start) = request.filter.since {
        clauses.push("created_at >= $start");
        parameters.insert("start".into(), Scalar::Integer(start));
    }
    if let Some(end) = request.filter.until {
        clauses.push("created_at < $end");
        parameters.insert("end".into(), Scalar::Integer(end));
    }
    if let Some(text) = &request.filter.text {
        clauses.push(match request.target {
            Target::Chats => "position(lower($text) IN lower(coalesce(title,'')))>0",
            Target::Messages => "position(lower($text) IN lower(content))>0",
            Target::Turns => {
                return Err(AppError::usage(
                    "turns have no text column; query their messages",
                ));
            }
        });
        parameters.insert("text".into(), Scalar::Text(text.clone()));
    }
    let (columns, grouping, default_order) = match request.group_by {
        Some(group) => {
            let column = match (request.target, group) {
                (_, GroupBy::Provider) => "provider",
                (Target::Messages, GroupBy::Role) => "role",
                (Target::Messages | Target::Turns, GroupBy::Chat) => "chat_id",
                _ => return Err(AppError::usage("this target cannot group by role or chat")),
            };
            (
                format!("{column} AS group_key,count(*) AS count"),
                format!(" GROUP BY {column}"),
                "count",
            )
        }
        None => ("*".to_owned(), String::new(), "id"),
    };
    if matches!(
        (request.target, request.order),
        (Target::Messages, Some(Order::UpdatedAt))
    ) {
        return Err(AppError::usage("messages only have a created_at timestamp"));
    }
    let order = request.order.map_or(default_order, |order| match order {
        Order::CreatedAt => "created_at",
        Order::UpdatedAt => "updated_at",
        Order::Id => "id",
    });
    let direction = if request.descending || (request.group_by.is_some() && request.order.is_none())
    {
        "DESC"
    } else {
        "ASC"
    };
    let filtering = if clauses.is_empty() {
        String::new()
    } else {
        format!(" WHERE {}", clauses.join(" AND "))
    };
    Ok(Query {
        nodes: None,
        selection: None,
        sql: format!(
            "SELECT {columns} FROM {relation} history{filtering}{grouping} ORDER BY {order} {direction}"
        ),
        parameters,
        limits: Limits {
            max_rows: u32::try_from(request.limit.clamp(1, 10_000)).unwrap_or(10_000),
            max_bytes: 16_000_000,
            timeout_ms: u32::try_from(timeout.as_millis())
                .unwrap_or(120_000)
                .clamp(1, 120_000),
        },
    })
}
