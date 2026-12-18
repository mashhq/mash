//! The compact read-only setup status used by status and Mashy.
use super::{Agent, Component, Connection};
use serde::Serialize;

#[derive(Debug, Serialize, schemars::JsonSchema)]
pub(crate) struct Summary {
    pub(super) attention: usize,
    pub(super) unverified: usize,
    pub(super) unconfigured: usize,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) connection_note: Option<&'static str>,
    pub(super) clients: Vec<ClientSummary>,
    /// The command that would make progress, or null when nothing is left.
    pub(super) next_action: Option<String>,
}

impl Summary {
    /// How many findings need attention, and the command that addresses them.
    pub(in crate::core) fn attention(&self) -> (usize, Option<&str>) {
        (self.attention, self.next_action.as_deref())
    }

    pub(in crate::core) fn assistant_agents(
        self,
    ) -> Vec<crate::shared::protocol::assistant::AgentStatus> {
        use crate::shared::protocol::assistant::{AgentStatus, Connection as Status};
        self.clients
            .into_iter()
            .map(|client| AgentStatus {
                agent: client.agent,
                connection: match client.connection {
                    Connection::None => Status::Missing,
                    Connection::McpOnly => Status::McpOnly,
                    Connection::Full => Status::Full,
                },
                unverified: u64::try_from(client.unverified).unwrap_or_default(),
            })
            .collect()
    }
}

#[derive(Debug, Serialize, schemars::JsonSchema)]
pub(super) struct ClientSummary {
    pub(super) agent: Agent,
    pub(super) expected: bool,
    pub(super) connection: Connection,
    /// Parts of an expected integration that are not installed.
    pub(super) missing: Vec<Component>,
    #[serde(skip)]
    pub(super) required: bool,
    pub(super) attention: usize,
    pub(super) unverified: usize,
    /// What would repair this agent, or null when nothing needs attention.
    pub(super) next_action: Option<String>,
}
