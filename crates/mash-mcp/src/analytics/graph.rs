//! `explore_links`: the links Mash already stores around one node, as the
//! dashboard's graph explorer reads them, or nodes found by label. Reads
//! only; bounded by the service.
use crate::{Mash, Operation};
use mash_app::analytics::QueryScope;
use mash_app::core::graph::Request;
use mash_app::shared::protocol::graph::{Find, NodeKind, NodeRef, Request as Around};
use rmcp::schemars;
use rmcp::{handler::server::wrapper::Parameters, model::CallToolResult, tool, tool_router};
use serde::Deserialize;

#[derive(Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub(crate) struct ExploreLinks {
    /// The node to read the links of; give this or `find`.
    #[serde(default)]
    node: Option<NodeRef>,
    /// Text a node's label contains (a project, chat title, topic, subject,
    /// file path, PR, commit or memory); give this or `node`.
    #[serde(default)]
    find: Option<String>,
    /// Only these kinds of node.
    #[serde(default)]
    kinds: Option<Vec<NodeKind>>,
    /// The chats links are read from: a period, projects, agents, as
    /// `query_analytics` takes them.
    #[serde(default)]
    scope: Option<QueryScope>,
    /// Authorized machines; all when absent.
    #[serde(default)]
    nodes: Option<Vec<String>>,
    /// Neighbours per kind of link and direction (default 12, at most 50),
    /// or nodes found (default 20, at most 50).
    #[serde(default)]
    limit: Option<u32>,
}

impl ExploreLinks {
    fn request(self) -> Result<Request, mash_model::AppError> {
        match (self.node, self.find) {
            (Some(focus), None) => Ok(Request::Neighbourhood(Around {
                focus,
                nodes: self.nodes,
                scope: self.scope,
                limit: self.limit,
                kinds: self.kinds,
                coverage: true,
            })),
            (None, Some(text)) => Ok(Request::Find(Find {
                text,
                nodes: self.nodes,
                scope: self.scope,
                kinds: self.kinds,
                limit: self.limit,
            })),
            _ => Err(mash_model::AppError::usage(
                "explore_links takes exactly one of node or find",
            )),
        }
    }
}

#[tool_router(router = graph_router, vis = "pub(crate)")]
impl Mash {
    #[tool(
        annotations(read_only_hint = true, destructive_hint = false),
        description = "Read the links Mash already stores around one thing, the graph the dashboard's explorer draws: chats in projects, a chat's chapters, the subjects of its choices, the PRs, issues, commits and files it referenced (made, edited, read or mentioned), its topics and their parents, the chats a memory cites and links between memories. find gives nodes whose label contains a text; node (kind, scope, key as find returns them) gives its neighbours, a capped number per kind of link and direction, latest first, with how many more there are (more), each link's evidence message (open it with view) and how many selected chats the derived links cover. Expand further by calling again with a neighbour. For counts across the whole history, query the graph_edges and graph_nodes views with query_analytics instead."
    )]
    async fn explore_links(&self, Parameters(input): Parameters<ExploreLinks>) -> CallToolResult {
        match input.request() {
            Ok(request) => self.execute(Operation::Graph(request)).await,
            Err(error) => crate::tool_result(Err(error)),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exactly_one_of_node_or_find() {
        let node: ExploreLinks = serde_json::from_str(
            r#"{"node":{"kind":"chat","scope":"laptop","key":"c1"},"limit":5}"#,
        )
        .unwrap();
        assert!(matches!(node.request(), Ok(Request::Neighbourhood(_))));
        let find: ExploreLinks = serde_json::from_str(r#"{"find":"sigma"}"#).unwrap();
        assert!(matches!(find.request(), Ok(Request::Find(_))));
        let neither: ExploreLinks = serde_json::from_str("{}").unwrap();
        assert!(neither.request().is_err());
    }
}
