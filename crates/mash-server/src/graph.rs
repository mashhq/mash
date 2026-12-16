//! The graph explorer's reads: one node's links and nodes found by label,
//! read through the analytics reader with the node's key bound in each
//! relation it reads (`analytics::graph`), so the group, the machines, the
//! selection and forgetting apply as they do to any analytical query, and a
//! node's links cost what that node holds, not what the history holds.
//! Bounded: a capped number of neighbours per kind of link and direction,
//! never the whole graph.
use crate::{ApiError, App, AppError, Identity, json};
use axum::Json;
use axum::extract::{Extension, State, rejection::JsonRejection};
use mash_history::history::analytics::{self, Scalar, graph::Read};
use mash_protocol::shared::protocol::graph::{
    Edge, Evidence, Find, Found, MAX_FOUND, More, Neighbourhood, Node, NodeKind, NodeRef, Relation,
    Request,
};
use std::collections::BTreeMap;

pub(super) fn routes() -> aide::axum::ApiRouter<App> {
    use aide::axum::routing::post;
    aide::axum::ApiRouter::new()
        .api_route("/v1/graph/neighbourhood", post(neighbourhood))
        .api_route("/v1/graph/find", post(find))
}

/// Run one read. A node's links are asked for again and again, so they do
/// not count derived coverage; that is read once, when asked.
async fn run(
    app: &App,
    identity: &Identity,
    nodes: Option<&Vec<String>>,
    scope: Option<&analytics::QueryScope>,
    read: Read,
) -> Result<analytics::ResultSet, AppError> {
    app.store
        .history()
        .analyze_uncovered(
            identity,
            &crate::analytics::nodes(app, identity),
            &query(nodes, scope, read),
        )
        .await
}

fn query(
    nodes: Option<&Vec<String>>,
    scope: Option<&analytics::QueryScope>,
    read: Read,
) -> analytics::Query {
    analytics::Query {
        nodes: nodes.cloned(),
        selection: scope.cloned(),
        sql: read.sql,
        parameters: read.parameters,
        limits: analytics::Limits {
            max_rows: 2000,
            max_bytes: 4 * 1024 * 1024,
            timeout_ms: 30_000,
        },
    }
}

async fn neighbourhood(
    State(app): State<App>,
    Extension(identity): Extension<Identity>,
    input: Result<Json<Request>, JsonRejection>,
) -> Result<Json<Neighbourhood>, ApiError> {
    let input = json(input)?;
    if input.focus.key.is_empty() || input.focus.key.len() > 4096 || input.focus.scope.len() > 4096
    {
        return Err(AppError::usage("a graph node needs a key of at most 4096 bytes").into());
    }
    let (nodes, scope) = (input.nodes.as_ref(), input.scope.as_ref());
    let links = run(
        &app,
        &identity,
        nodes,
        scope,
        analytics::graph::links(&input.focus, input.limit()),
    )
    .await?;
    let mut answer = assemble(&input, &links.rows);
    let mut named: Vec<NodeRef> = answer.nodes.iter().map(|node| node.id.clone()).collect();
    named.push(input.focus.clone());
    let labelled = match analytics::graph::labels(&named) {
        Some(read) => run(&app, &identity, nodes, scope, read).await?.rows,
        None => Vec::new(),
    };
    let labels: BTreeMap<NodeRef, Node> = labelled
        .iter()
        .filter_map(|row| node(row))
        .map(|node| (node.id.clone(), node))
        .collect();
    for shown in &mut answer.nodes {
        if let Some(found) = labels.get(&shown.id) {
            shown.clone_from(found);
        }
    }
    answer.focus = labels.get(&input.focus).cloned();
    if input.coverage {
        // The derived fields links come from, counted the way any query
        // reading `graph_edges` counts them; the statement reads no row.
        answer.coverage = app
            .store
            .history()
            .analyze(
                &identity,
                &crate::analytics::nodes(&app, &identity),
                &query(
                    nodes,
                    scope,
                    Read {
                        sql: "SELECT relation FROM graph_edges LIMIT 0".into(),
                        parameters: BTreeMap::new(),
                    },
                ),
            )
            .await?
            .provenance
            .coverage;
    }
    Ok(Json(answer))
}

/// The neighbourhood the rows of `analytics::graph::links` describe, keeping
/// only the kinds asked for; nodes carry their identity until labelled.
fn assemble(input: &Request, rows: &[Vec<Scalar>]) -> Neighbourhood {
    let wanted = |kind: NodeKind| {
        input
            .kinds
            .as_ref()
            .is_none_or(|kinds| kinds.contains(&kind))
    };
    let mut nodes = BTreeMap::<NodeRef, Node>::new();
    let mut edges = Vec::new();
    let mut groups = BTreeMap::<(Relation, NodeKind, bool), (u32, u64)>::new();
    for row in rows {
        let [
            relation,
            detail,
            outward,
            kind,
            scope,
            key,
            evidence_node,
            chat,
            message,
            _at,
            total,
        ] = row.as_slice()
        else {
            continue;
        };
        let (Some(relation), Some(kind), Some(key)) = (
            text(relation).as_deref().and_then(Relation::parse),
            text(kind).as_deref().and_then(NodeKind::parse),
            text(key),
        ) else {
            continue;
        };
        if !wanted(kind) {
            continue;
        }
        let outward = matches!(outward, Scalar::Boolean(true));
        let other = NodeRef {
            kind,
            scope: text(scope).unwrap_or_default(),
            key,
        };
        let group = groups.entry((relation, kind, outward)).or_default();
        group.0 += 1;
        group.1 = number(total).unwrap_or(0);
        nodes.entry(other.clone()).or_insert_with(|| Node {
            id: other.clone(),
            label: None,
            detail: None,
            level: None,
            chats: None,
            friction: None,
            at: None,
        });
        let (from, to) = if outward {
            (input.focus.clone(), other)
        } else {
            (other, input.focus.clone())
        };
        edges.push(Edge {
            relation,
            from,
            to,
            detail: text(detail),
            evidence: match (text(evidence_node), text(chat)) {
                (Some(node), Some(chat_id)) => Some(Evidence {
                    node,
                    chat_id,
                    message_id: text(message),
                }),
                _ => None,
            },
        });
    }
    let more = groups
        .into_iter()
        .filter(|(_, (shown, total))| u64::from(*shown) < *total)
        .map(|((relation, kind, outward), (shown, total))| More {
            relation,
            kind,
            outward,
            shown,
            total,
        })
        .collect();
    Neighbourhood {
        focus: None,
        nodes: nodes.into_values().collect(),
        edges,
        more,
        coverage: Vec::new(),
    }
}

async fn find(
    State(app): State<App>,
    Extension(identity): Extension<Identity>,
    input: Result<Json<Find>, JsonRejection>,
) -> Result<Json<Found>, ApiError> {
    let input = json(input)?;
    let text = input.text.trim();
    if text.is_empty() || text.len() > 200 {
        return Err(AppError::usage("find takes a text of 1 to 200 bytes").into());
    }
    let kinds = input
        .kinds
        .clone()
        .unwrap_or_else(|| NodeKind::ALL.to_vec());
    let limit = input.limit.unwrap_or(20).clamp(1, MAX_FOUND);
    let Some(read) = analytics::graph::find(text, &kinds, limit) else {
        return Ok(Json(Found { nodes: Vec::new() }));
    };
    let found = run(
        &app,
        &identity,
        input.nodes.as_ref(),
        input.scope.as_ref(),
        read,
    )
    .await?;
    Ok(Json(Found {
        nodes: found.rows.iter().filter_map(|row| node(row)).collect(),
    }))
}

/// A node from a row in the columns of `analytics::graph::labels`.
fn node(row: &[Scalar]) -> Option<Node> {
    let [kind, scope, key, label, detail, level, chats, friction, at] = row else {
        return None;
    };
    Some(Node {
        id: NodeRef {
            kind: text(kind).as_deref().and_then(NodeKind::parse)?,
            scope: text(scope).unwrap_or_default(),
            key: text(key)?,
        },
        label: text(label),
        detail: text(detail),
        level: number(level).and_then(|level| u32::try_from(level).ok()),
        chats: number(chats),
        friction: number(friction),
        at: integer(at),
    })
}

fn text(value: &Scalar) -> Option<String> {
    match value {
        Scalar::Text(text) => Some(text.clone()),
        _ => None,
    }
}

fn integer(value: &Scalar) -> Option<i64> {
    match value {
        Scalar::Integer(value) => Some(*value),
        // A bigint beyond what JSON keeps exactly arrives as text.
        Scalar::Text(text) => text.parse().ok(),
        _ => None,
    }
}

fn number(value: &Scalar) -> Option<u64> {
    integer(value).and_then(|value| u64::try_from(value).ok())
}

#[cfg(test)]
mod tests;
