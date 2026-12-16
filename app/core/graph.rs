//! The graph explorer's reads through the service: one node's links and
//! nodes found by label. The service reads them from the `graph_edges` and
//! `graph_nodes` analytics views; this machine relays, with its credential,
//! and masks every label and detail under its output policy.
use super::required_shared;
use crate::shared::client::graph as service;
use crate::shared::protocol::graph::{Find, Found, Neighbourhood, Node, Request as Around};
use crate::{AppError, config::ResolvedConfig};
use serde::{Deserialize, Serialize};

/// What is asked of the service.
#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(tag = "action", rename_all = "snake_case")]
pub enum Request {
    Neighbourhood(Around),
    Find(Find),
}

/// What the service answered, masked.
#[derive(Debug, Clone, Serialize)]
#[serde(untagged)]
pub enum Response {
    Neighbourhood(Box<Neighbourhood>),
    Found(Found),
}

pub(super) async fn execute(
    configuration: &ResolvedConfig,
    request: Request,
) -> Result<Response, AppError> {
    let server = required_shared(configuration)?;
    let output = configuration.redaction.output();
    let mask = |node: &mut Node| {
        node.label = node.label.as_deref().map(|text| output.text(text));
        node.detail = node.detail.as_deref().map(|text| output.text(text));
        node.id.key = output.text(&node.id.key);
        node.id.scope = output.text(&node.id.scope);
    };
    Ok(match request {
        Request::Neighbourhood(input) => {
            let mut found = service::neighbourhood(server, &input).await?;
            found.focus.iter_mut().for_each(mask);
            found.nodes.iter_mut().for_each(mask);
            for edge in &mut found.edges {
                edge.detail = edge.detail.as_deref().map(|text| output.text(text));
                for end in [&mut edge.from, &mut edge.to] {
                    end.key = output.text(&end.key);
                    end.scope = output.text(&end.scope);
                }
            }
            Response::Neighbourhood(Box::new(found))
        }
        Request::Find(input) => {
            let mut found = service::find(server, &input).await?;
            found.nodes.iter_mut().for_each(mask);
            Response::Found(found)
        }
    })
}
