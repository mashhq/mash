//! The graph explorer's reads: one node's links and nodes found by label,
//! read through the analytics reader from the `graph_edges` and
//! `graph_nodes` views, so the group, the machines, the selection and
//! forgetting apply as they do to any analytical query. Bounded: a capped
//! number of neighbours per kind of link and direction, never the whole
//! graph.
use crate::{ApiError, App, AppError, Identity, json};
use axum::Json;
use axum::extract::{Extension, State, rejection::JsonRejection};
use mash_app::analytics::{self, FieldCoverage, Scalar};
use mash_app::shared::protocol::graph::{
    Edge, Evidence, Find, Found, MAX_FOUND, More, Neighbourhood, Node, NodeKind, NodeRef, Relation,
    Request,
};
use std::collections::{BTreeMap, BTreeSet};

pub(super) fn routes() -> aide::axum::ApiRouter<App> {
    use aide::axum::routing::post;
    aide::axum::ApiRouter::new()
        .api_route("/v1/graph/neighbourhood", post(neighbourhood))
        .api_route("/v1/graph/find", post(find))
}

async fn run(
    app: &App,
    identity: &Identity,
    nodes: Option<&Vec<String>>,
    scope: Option<&analytics::QueryScope>,
    sql: String,
    parameters: BTreeMap<String, Scalar>,
) -> Result<analytics::ResultSet, AppError> {
    app.store
        .history()
        .analyze(
            identity,
            &crate::analytics::nodes(app, identity),
            &analytics::Query {
                nodes: nodes.cloned(),
                selection: scope.cloned(),
                sql,
                parameters,
                limits: analytics::Limits {
                    max_rows: 2000,
                    max_bytes: 4 * 1024 * 1024,
                    timeout_ms: 30_000,
                },
            },
        )
        .await
}

fn focus_parameters(focus: &NodeRef) -> BTreeMap<String, Scalar> {
    BTreeMap::from([
        ("kind".into(), Scalar::Text(focus.kind.as_str().into())),
        ("scope".into(), Scalar::Text(focus.scope.clone())),
        ("key".into(), Scalar::Text(focus.key.clone())),
    ])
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
    let mut parameters = focus_parameters(&input.focus);
    parameters.insert("limit".into(), Scalar::Integer(i64::from(input.limit())));
    let links = run(
        &app,
        &identity,
        input.nodes.as_ref(),
        input.scope.as_ref(),
        analytics::graph::NEIGHBOURHOOD.into(),
        parameters,
    )
    .await?;
    let focus = run(
        &app,
        &identity,
        input.nodes.as_ref(),
        input.scope.as_ref(),
        analytics::graph::FOCUS.into(),
        focus_parameters(&input.focus),
    )
    .await?;
    let mut answer = assemble(&input, &links.rows);
    answer.focus = focus.rows.first().and_then(|row| node(row));
    answer.coverage = links.provenance.coverage;
    Ok(Json(answer))
}

/// The neighbourhood the rows of `analytics::graph::NEIGHBOURHOOD` describe, keeping only
/// the kinds asked for.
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
            total,
            label,
            node_detail,
            level,
            chats,
            friction,
            at,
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
            label: text(label),
            detail: text(node_detail),
            level: number(level).and_then(|level| u32::try_from(level).ok()),
            chats: number(chats),
            friction: number(friction),
            at: integer(at),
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
        coverage: Vec::<FieldCoverage>::new(),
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
    let kinds = input.kinds.as_ref().map_or_else(
        || NodeKind::ALL.into_iter().collect(),
        |kinds| kinds.iter().copied().collect::<BTreeSet<_>>(),
    );
    if kinds.is_empty() {
        return Ok(Json(Found { nodes: Vec::new() }));
    }
    let mut parameters = BTreeMap::from([("text".into(), Scalar::Text(text.to_lowercase()))]);
    let mut names = Vec::new();
    for (index, kind) in kinds.iter().enumerate() {
        let name = format!("kind{index}");
        names.push(format!("${name}"));
        parameters.insert(name, Scalar::Text(kind.as_str().into()));
    }
    let limit = input.limit.unwrap_or(20).clamp(1, MAX_FOUND);
    let sql = analytics::graph::find(&names, limit);
    let found = run(
        &app,
        &identity,
        input.nodes.as_ref(),
        input.scope.as_ref(),
        sql,
        parameters,
    )
    .await?;
    Ok(Json(Found {
        nodes: found.rows.iter().filter_map(|row| node(row)).collect(),
    }))
}

/// A node from a row of `graph_nodes` columns.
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
