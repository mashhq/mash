//! The tools available on one MCP connection.
use super::Mash;

impl Mash {
    /// The tools as agents see them: every tool the SDK registered, each with
    /// its input schema reduced to what a model needs to call it.
    pub(crate) fn tools() -> rmcp::handler::server::router::tool::ToolRouter<Self> {
        let mut router = Self::tool_router()
            + Self::analytics_tools()
            + Self::acting_routers()
            + Self::assistant_router()
            + Self::insights_app_router();
        for route in router.map.values_mut() {
            route.attr.input_schema =
                std::sync::Arc::new(super::schema::plain(&route.attr.input_schema));
        }
        router
    }

    /// The tools one kind of server offers.
    pub(super) fn offering(
        offered: Offered,
        allow_sql: bool,
    ) -> rmcp::handler::server::router::tool::ToolRouter<Self> {
        let mut router = Self::tools();
        if offered == Offered::Lean {
            router.map.retain(|name, _| LEAN.contains(&name.as_ref()));
        } else if !allow_sql {
            router.remove_route("describe_analytics");
            router.remove_route("query_analytics");
        }
        router
    }

    /// The tools this process serves. A process serves one MCP connection,
    /// so what it offers is settled once, when it starts.
    pub(super) fn served() -> rmcp::handler::server::router::tool::ToolRouter<Self> {
        Self::offering(
            OFFERED.get().copied().unwrap_or_default(),
            std::env::var("MASH_MCP_ALLOW_SQL").as_deref() == Ok("1"),
        )
    }
}

/// Which tools a server offers.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Offered {
    /// Full agent tools. Raw SQL is offered with explicit opt-in.
    #[default]
    All,
    /// Only finding and reading history and memories: for a model with little
    /// context to spare, or an agent that should not write or maintain.
    Lean,
}

/// The lean set. Each of these only reads.
const LEAN: [&str; 8] = [
    "search",
    "list_chats",
    "view",
    "list_records",
    "recall_records",
    "get_record",
    "status",
    "help",
];

pub(super) static OFFERED: std::sync::OnceLock<Offered> = std::sync::OnceLock::new();
