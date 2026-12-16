//! The graph explorer's reads, built by the service for one node at a time:
//! its links ([`links`]), the labels of the nodes they reach ([`labels`])
//! and nodes found by label ([`find`]). Each reads the scoped relations
//! (`chats`, `references`, `chapter_notes`, ...) with the node's key bound
//! in the relation it filters, so PostgreSQL reads that node's rows by
//! their keys rather than the whole history; the `graph_edges` and
//! `graph_nodes` views describe the same links for agents' own SQL. They run
//! through the analytics reader like any query, so the group, the machines,
//! the selection and forgetting apply alike, and their PostgreSQL tests run
//! them as served.
use super::Scalar;
use crate::shared::protocol::graph::{NodeKind, NodeRef};
use std::collections::BTreeMap;

mod find;
mod labels;
mod links;
pub use find::find;
pub use labels::labels;
pub use links::links;

/// A statement and the values its `$names` bind.
pub struct Read {
    pub sql: String,
    pub parameters: BTreeMap<String, Scalar>,
}

/// The repository a commit or file is scoped by, and none for the rest, as
/// the expression over a `references` row named `r`.
const REFERENCE_SCOPE: &str =
    "CASE WHEN r.kind IN ('commit','file') THEN coalesce(r.repository,'') ELSE '' END";

/// The strongest way a chat touched a reference: made, edited, read, mentioned.
const STRONGEST: &str = "CASE min(CASE r.relation WHEN 'made' THEN 0 WHEN 'edited' THEN 1 \
     WHEN 'read' THEN 2 ELSE 3 END) WHEN 0 THEN 'made' WHEN 1 THEN 'edited' WHEN 2 THEN 'read' \
     ELSE 'mentioned' END";

const fn is_reference(kind: NodeKind) -> bool {
    matches!(
        kind,
        NodeKind::PullRequest | NodeKind::Issue | NodeKind::Commit | NodeKind::File
    )
}

/// Binds values under fresh names, `$v0`, `$v1`, ...
#[derive(Default)]
struct Binder {
    parameters: BTreeMap<String, Scalar>,
}

impl Binder {
    fn text(&mut self, value: &str) -> String {
        let name = format!("v{}", self.parameters.len());
        self.parameters
            .insert(name.clone(), Scalar::Text(value.into()));
        format!("${name}")
    }

    fn integer(&mut self, value: i64) -> String {
        let name = format!("v{}", self.parameters.len());
        self.parameters.insert(name.clone(), Scalar::Integer(value));
        format!("${name}")
    }

    fn read(self, sql: String) -> Read {
        Read {
            sql,
            parameters: self.parameters,
        }
    }
}

/// Every node in `nodes` of `kind`.
fn of(nodes: &[NodeRef], kind: NodeKind) -> Vec<&NodeRef> {
    nodes.iter().filter(|node| node.kind == kind).collect()
}

#[cfg(test)]
mod tests;
