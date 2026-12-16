//! The graph explorer's reads: one node's links and nodes found by label,
//! relayed to the service with this machine's credential and masked under
//! its output policy. Read-only, bounded by the service.
use std::sync::Arc;

use aide::axum::ApiRouter;
use axum::extract::{Query, State};
use axum::response::{IntoResponse, Response};
use mash_app::analytics::QueryScope;
use mash_app::core::graph::{Request as Graph, Response as Answer};
use mash_app::shared::protocol::graph::{self, Found, Neighbourhood, NodeKind, NodeRef};
use mash_model::AppError;

use super::{Dash, Operation, Request, core};

const NEIGHBOURHOOD: &str = "/api/graph/neighbourhood";
const FIND: &str = "/api/graph/find";

pub(super) fn routes(router: ApiRouter<Arc<Dash>>) -> ApiRouter<Arc<Dash>> {
    use super::contract::reads;
    use aide::axum::routing::get_with;
    router
        .api_route(
            NEIGHBOURHOOD,
            get_with(
                neighbourhood,
                reads::<Neighbourhood>(
                    NEIGHBOURHOOD,
                    "One node's links and neighbours, a capped number per kind of link, masked, with what was left out and how many chats the derived links cover.",
                ),
            ),
        )
        .api_route(
            FIND,
            get_with(
                find,
                reads::<Found>(
                    FIND,
                    "Nodes whose label contains a text, those under the most chats first, masked.",
                ),
            ),
        )
}

/// The chats links are read from: a period, a project, an agent and a
/// machine, each optional, and the kinds of node to show. Each route's
/// parameters carry them; a flattened struct would read numbers as text.
struct Filters<'a> {
    start: Option<i64>,
    end: Option<i64>,
    project: Option<&'a str>,
    agent: Option<&'a str>,
    machine: Option<&'a str>,
    kinds: Option<&'a str>,
}

impl Filters<'_> {
    fn scope(&self) -> Result<Option<QueryScope>, AppError> {
        let agents = self
            .agent
            .filter(|agent| !agent.is_empty())
            .map(|agent| {
                agent
                    .parse()
                    .map(|agent| vec![agent])
                    .map_err(|_| AppError::usage("unknown agent"))
            })
            .transpose()?;
        let projects = self
            .project
            .filter(|project| !project.is_empty())
            .map(|project| vec![project.to_owned()]);
        if self.start.is_none() && self.end.is_none() && agents.is_none() && projects.is_none() {
            return Ok(None);
        }
        Ok(Some(QueryScope {
            start: self.start,
            end: self.end,
            projects,
            agents,
            ..QueryScope::default()
        }))
    }

    fn nodes(&self) -> Option<Vec<String>> {
        self.machine
            .filter(|machine| !machine.is_empty())
            .map(|machine| vec![machine.to_owned()])
    }

    fn kinds(&self) -> Result<Option<Vec<NodeKind>>, AppError> {
        self.kinds
            .filter(|kinds| !kinds.is_empty())
            .map(|kinds| {
                kinds
                    .split(',')
                    .map(|kind| {
                        NodeKind::parse(kind.trim())
                            .ok_or_else(|| AppError::usage("unknown kind of graph node"))
                    })
                    .collect()
            })
            .transpose()
    }
}

macro_rules! filters {
    ($params:expr) => {
        Filters {
            start: $params.start,
            end: $params.end,
            project: $params.project.as_deref(),
            agent: $params.agent.as_deref(),
            machine: $params.machine.as_deref(),
            kinds: $params.kinds.as_deref(),
        }
    };
}

#[derive(serde::Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(rename = "GraphNeighbourhoodParams")]
struct NeighbourhoodParams {
    kind: NodeKind,
    #[serde(default)]
    scope: String,
    key: String,
    /// Neighbours per kind of link and direction (default 12, at most 50).
    #[serde(default)]
    limit: Option<u32>,
    /// Inclusive and exclusive UTC epoch milliseconds of the chats read.
    #[serde(default)]
    start: Option<i64>,
    #[serde(default)]
    end: Option<i64>,
    /// A chat's recorded project, as the chat list's project filter names it.
    #[serde(default)]
    project: Option<String>,
    #[serde(default)]
    agent: Option<String>,
    /// A machine's node ID.
    #[serde(default)]
    machine: Option<String>,
    /// Kinds of node to show, separated by commas; all when absent.
    #[serde(default)]
    kinds: Option<String>,
    /// Also count the chats the derived links cover: once per start.
    #[serde(default)]
    coverage: bool,
}

async fn neighbourhood(
    State(state): State<Arc<Dash>>,
    Query(params): Query<NeighbourhoodParams>,
) -> Response {
    let filters = filters!(params);
    let request = || -> Result<Graph, AppError> {
        Ok(Graph::Neighbourhood(graph::Request {
            focus: NodeRef {
                kind: params.kind,
                scope: params.scope.clone(),
                key: params.key.clone(),
            },
            nodes: filters.nodes(),
            scope: filters.scope()?,
            limit: params.limit,
            kinds: filters.kinds()?,
            coverage: params.coverage,
        }))
    };
    answer(&state, request()).await
}

#[derive(serde::Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(rename = "GraphFindParams")]
struct FindParams {
    text: String,
    #[serde(default)]
    limit: Option<u32>,
    /// Inclusive and exclusive UTC epoch milliseconds of the chats read.
    #[serde(default)]
    start: Option<i64>,
    #[serde(default)]
    end: Option<i64>,
    /// A chat's recorded project, as the chat list's project filter names it.
    #[serde(default)]
    project: Option<String>,
    #[serde(default)]
    agent: Option<String>,
    /// A machine's node ID.
    #[serde(default)]
    machine: Option<String>,
    /// Kinds of node to show, separated by commas; all when absent.
    #[serde(default)]
    kinds: Option<String>,
}

async fn find(State(state): State<Arc<Dash>>, Query(params): Query<FindParams>) -> Response {
    let filters = filters!(params);
    let request = || -> Result<Graph, AppError> {
        Ok(Graph::Find(graph::Find {
            text: params.text.clone(),
            nodes: filters.nodes(),
            scope: filters.scope()?,
            kinds: filters.kinds()?,
            limit: params.limit,
        }))
    };
    answer(&state, request()).await
}

async fn answer(state: &Dash, request: Result<Graph, AppError>) -> Response {
    let result = match request {
        Ok(request) => {
            core::execute(Request {
                paths: state.paths.clone(),
                operation: Operation::Graph(request),
            })
            .await
        }
        Err(error) => Err(error),
    };
    match result {
        Ok(core::Response::Graph(Answer::Neighbourhood(found))) => {
            axum::Json(*found).into_response()
        }
        Ok(core::Response::Graph(Answer::Found(found))) => axum::Json(found).into_response(),
        Ok(_) => super::json_result(Err(AppError::internal("unexpected graph answer"))),
        Err(error) => super::json_result(Err(error)),
    }
}
