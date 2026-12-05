//! Scoped retained-history facts, without claiming that unseen history is absent.
use crate::{AppError, provider::Provider};
use rmcp::schemars;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Default, Deserialize, Serialize, schemars::JsonSchema, clap::Args)]
#[serde(default, deny_unknown_fields)]
pub struct Scope {
    #[arg(long, requires = "coverage")]
    pub provider: Vec<Provider>,
    #[arg(long, requires = "coverage")]
    pub node: Vec<String>,
    /// Inclusive message timestamp in Unix seconds.
    #[arg(long, requires = "coverage")]
    pub after: Option<i64>,
    /// Exclusive message timestamp in Unix seconds.
    #[arg(long, requires = "coverage")]
    pub before: Option<i64>,
}

impl Scope {
    fn selection(&self) -> crate::search_filter::Selection {
        crate::search_filter::Selection {
            provider: self.provider.clone(),
            node: self.node.clone(),
            after: self.after,
            before: self.before,
            ..Default::default()
        }
    }
    pub fn validate(&self) -> Result<(), AppError> {
        self.selection().resolve("local")?;
        if self.after.zip(self.before).is_some_and(|(a, b)| a >= b) {
            return Err(AppError::usage(
                "coverage after must be earlier than before",
            ));
        }
        Ok(())
    }
    pub(crate) fn includes(&self, node: &str) -> bool {
        self.node.is_empty() || self.node.iter().any(|value| value == node)
    }
}

#[derive(Debug, Serialize, schemars::JsonSchema)]
#[schemars(rename = "CoverageReport")]
pub(crate) struct Report {
    pub(crate) scope: Scope,
    /// False: scan success and retained rows do not prove complete provider history.
    pub(super) absence_proven: bool,
    pub(crate) members: Vec<Member>,
    pub(crate) unavailable_nodes: Vec<String>,
    pub(super) limitations: Vec<Limitation>,
}

#[derive(Debug, Serialize, schemars::JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub(super) enum Limitation {
    SourceFreshnessNotChecked,
    HistoricalScanScopeUnrecorded,
    ProviderScanStateUnreported,
}

#[derive(Debug, Serialize, schemars::JsonSchema)]
pub struct Member {
    pub(crate) node_id: String,
    pub(crate) source_silver: Option<crate::silver::certificate::Certificate>,
    /// Scoped canonical row counts; null when this source does not report them.
    pub(crate) retained: Option<Retained>,
    /// Local scan evidence only; null when the publisher does not report it.
    pub(crate) providers: Option<Vec<Scan>>,
}

pub use crate::storage::coverage::Retained;

#[derive(Debug, Serialize, schemars::JsonSchema)]
pub(crate) struct Scan {
    pub(super) provider: Provider,
    pub(super) configured: bool,
    /// Completion of a recorded scan, not completeness of all historical chats.
    pub(super) state: crate::silver::certificate::Completeness,
    pub(super) rejected_sources: u64,
}

pub(super) async fn server(
    configuration: &crate::config::ResolvedConfig,
    scope: Scope,
) -> Result<Report, AppError> {
    scope.validate()?;
    let freshness = crate::shared::freshness(super::required_shared(configuration)?).await?;
    let members = server_members(&freshness, &scope)?;
    let unavailable_nodes = scope
        .node
        .iter()
        .filter(|id| !members.iter().any(|member| &member.node_id == *id))
        .cloned()
        .collect();
    Ok(Report {
        scope,
        absence_proven: false,
        members,
        unavailable_nodes,
        limitations: vec![
            Limitation::SourceFreshnessNotChecked,
            Limitation::HistoricalScanScopeUnrecorded,
            Limitation::ProviderScanStateUnreported,
        ],
    })
}

pub fn server_members(
    freshness: &crate::shared::Freshness,
    scope: &Scope,
) -> Result<Vec<Member>, AppError> {
    let unscoped = scope.provider.is_empty() && scope.after.is_none() && scope.before.is_none();
    freshness
        .nodes
        .iter()
        .filter(|node| scope.includes(&node.node_id))
        .map(|node| {
            let chats = u64::try_from(node.chats)
                .map_err(|_| AppError::shared("invalid service chat count"))?;
            let messages = u64::try_from(node.messages)
                .map_err(|_| AppError::shared("invalid service message count"))?;
            Ok(Member {
                node_id: node.node_id.clone(),
                source_silver: node.source_silver.clone(),
                providers: None,
                retained: unscoped.then_some(Retained {
                    chats,
                    messages,
                    earliest_message_at: None,
                    latest_message_at: None,
                }),
            })
        })
        .collect()
}
