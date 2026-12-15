use super::{
    DashCommand, InsightsCommand, ModelsCommand, SearchArguments, ServicesCommand, analytics,
    request, usage,
};
use crate::provider::Provider;
use clap::Subcommand;
use std::path::PathBuf;

#[derive(Debug, Clone, Subcommand)]
pub(super) enum Command {
    /// Set up Mash with a terminal wizard, or accept defaults with --yes.
    ///
    /// The one command for a new computer. When no Mash service is configured
    /// and none runs here, setup starts one as `mash services start` does:
    /// on Linux and Apple-silicon macOS without containers (the first start
    /// downloads PostgreSQL and Qdrant, about 140 MB on Linux and 120 MB on
    /// macOS), on Windows with
    /// Docker or Podman (about 0.6 GB of images).
    /// --no-services never starts one, and --join connects to a
    /// service running elsewhere instead.
    /// Setup checks the service before saving settings and connecting agents.
    /// Use --no-index to save settings and connect agents before uploading
    /// history; that needs no service and starts none.
    ///
    /// Agents are connected through their own CLIs, which edit their user
    /// settings: ~/.claude.json, ~/.claude/settings.json and ~/.claude/plugins
    /// for Claude Code, ~/.codex/config.toml and ~/.codex/plugins for Codex,
    /// ~/.copilot/mcp-config.json, config.json and installed-plugins for
    /// GitHub Copilot CLI, ~/.config/opencode/opencode.json(c) for opencode,
    /// ~/.gemini/config for antigravity (`agy`). Cursor's CLI cannot, so Mash
    /// itself writes its "mash" server in ~/.cursor/mcp.json and the folder
    /// ~/.cursor/plugins/local/mash. The last three get a plugin folder under
    /// ~/.mash/plugin. Mash's config.toml records the agents, so `mash status --installation` reports one that loses
    /// Mash. Each `undo` names a remove command, or for opencode and cursor what to delete by hand.
    /// `mash uninstall` lists everything Mash set up and removes it with --yes.
    Init {
        /// Accept defaults without prompting (also used automatically without a terminal).
        #[arg(short = 'y', long)]
        yes: bool,
        /// Replace an existing configuration (kept as config.toml.previous).
        #[arg(long)]
        force: bool,
        /// Leave agent settings unchanged.
        #[arg(long)]
        no_agents: bool,
        /// Save settings and connect agents, then upload history later with mash index.
        #[arg(long)]
        no_index: bool,
        /// Never start the Mash service on this computer; fail when none is
        /// configured or running. For scripts that must not start containers.
        #[arg(long)]
        no_services: bool,
        /// Explicitly backfill memory with this signed-in agent, codex or
        /// claude-code (last 3 days by default).
        #[arg(long, value_enum)]
        backfill_memory: Option<crate::core::installation::Agent>,
        /// Plugin marketplace to add: a GitHub owner/repo, URL or local path.
        #[arg(long, default_value = crate::core::MARKETPLACE)]
        marketplace: String,
        /// Connect this machine to the Mash service with the join string that
        /// `mash-server --add-node` printed. It holds this machine's token.
        #[arg(long, value_name = "JOIN_STRING")]
        join: Option<String>,
    },
    /// List chat metadata without inference, ordered by activity, creation or title.
    ListChats {
        #[command(flatten)]
        input: Box<crate::chat_catalog::Request>,
        /// List only this machine's chats in the Mash service.
        #[arg(long, conflicts_with = "shared")]
        local: bool,
        /// Kept for installed clients. The default includes every authorized machine.
        #[arg(long, hide = true)]
        shared: bool,
        /// Include metadata source outcomes and listing/merge timings.
        #[arg(long)]
        diagnostics: bool,
    },
    #[command(visible_alias = "mem")]
    Memory(request::MemoryArguments),
    /// Discover and index supported local histories.
    Index {
        /// Read every admitted source again.
        #[arg(long, conflicts_with = "watch")]
        full: bool,
        /// Keep indexes synchronized until interrupted.
        #[arg(long)]
        watch: bool,
        /// Quiet period before a watch refresh (milliseconds).
        #[arg(long, requires = "watch", default_value = "1000", value_parser = clap::value_parser!(u64).range(50..=60_000))]
        debounce_ms: u64,
        /// Restrict indexing to a supported provider.
        #[arg(long, value_name = "PROVIDER")]
        provider: Vec<Provider>,
        /// Admit sources modified within this many days.
        #[arg(long, value_name = "DAYS")]
        since_days: Option<u32>,
        /// Admit source history regardless of age.
        #[arg(long)]
        all_history: bool,
        /// Read every admitted source again, even where nothing has changed.
        /// Use it after upgrading to a release that reads an agent's history
        /// differently; unchanged chats keep their search data.
        #[arg(long, conflicts_with = "watch")]
        reread: bool,
    },
    /// Search indexed chats or messages.
    Search {
        /// Words or a question to find in saved chats.
        query: String,
        /// Retrieval intent: exact-mention (every word in any order, or a "quoted"
        /// phrase; no models) or related-discussion (by meaning, needs models);
        /// defaults to views.query.intent, which is exact-mention unless configured.
        #[arg(long, value_enum)]
        intent: Option<crate::views::exact::Intent>,
        /// Results per page (1–200); defaults to views.query.limit (20).
        #[arg(long)]
        limit: Option<usize>,
        /// Page offset into the ranked results (below 200 chats or 50 messages);
        /// continue with the returned `next_offset`.
        #[arg(long, default_value_t = 0)]
        offset: usize,
        /// Result granularity; defaults to views.query.unit (chats).
        #[arg(long, value_enum)]
        unit: Option<crate::search_results::SearchUnit>,
        /// Override the hybrid fusion rank constant (1–1000).
        #[arg(long)]
        fusion_rank_constant: Option<u16>,
        /// Override the lexical candidate weight (1–100).
        #[arg(long)]
        lexical_weight: Option<u16>,
        /// Override the semantic candidate weight (1–100).
        #[arg(long)]
        semantic_weight: Option<u16>,
        /// Override how much newer messages are favoured (0–100; 0 is off).
        #[arg(long)]
        recency_weight: Option<u16>,
        /// Override hybrid ranking for this request; defaults to views.query.ranking.
        #[arg(long, value_enum)]
        ranking: Option<crate::views::config::Ranking>,
        /// Vector retrieval for this related-discussion request, using the service default when omitted.
        #[arg(long, value_enum)]
        vector_search: Option<crate::views::vector::Algorithm>,
        /// HNSW search breadth for this request (1–4096, default 200).
        #[arg(long, requires = "vector_search")]
        hnsw_ef: Option<usize>,
        /// Include resolved retrieval policy, source outcomes and core timing.
        #[arg(long)]
        diagnostics: bool,
        #[command(flatten)]
        filters: Box<SearchArguments>,
        /// Kept for installed clients. Searches always use the Mash service.
        #[arg(long, hide = true)]
        shared: bool,
        /// Select this machine's history in the Mash service.
        #[arg(long, conflicts_with = "shared")]
        local: bool,
        /// Search while typing, with prefix and typo matching, up to 20 chats.
        /// The scope and filters select which machines and chats to search.
        #[arg(
            long,
            conflicts_with_all = [
                "shared", "local", "intent", "offset", "unit",
                "fusion_rank_constant", "lexical_weight", "semantic_weight",
                "recency_weight", "ranking", "diagnostics", "vector_search", "hnsw_ef",
            ]
        )]
        live: bool,
        /// Print a completed service search as a JSON-lines update.
        #[arg(long, conflicts_with_all = ["shared", "local", "offset", "diagnostics"])]
        stream: bool,
        /// With --stream: local (this machine), all, or node:<machine>.
        #[arg(long, requires = "stream", default_value = "all")]
        scope: String,
    },
    /// Return a message, by message ID, and adjacent context.
    View {
        /// Message ID: copy lookup.view.id from a list-chats row or search result.
        /// A chat ID opens that chat at its first message.
        #[arg(value_name = "MESSAGE_ID")]
        id: String,
        /// Also return up to N messages before and after the message.
        #[arg(long, value_name = "N", default_value_t = 0)]
        context: u32,
        /// Read context from this machine.
        #[arg(long = "node", alias = "shared", value_name = "NODE_ID")]
        shared: Option<String>,
    },
    /// Report service readiness and pending uploads. Use --installation to inspect agent setup.
    Status {
        /// Inspect agent integrations and the configured Mash service.
        #[arg(long, conflicts_with_all = ["coverage", "shared"])]
        installation: bool,
        /// Inspect only this agent and require its integration (repeatable).
        /// Without it, every agent is inspected; the command exits 1 when an
        /// expected agent (named here, connected by `mash init`, or configured
        /// for Mash) needs attention.
        #[arg(long, value_enum, requires = "installation")]
        agent: Vec<crate::core::installation::Agent>,
        /// Launch configured stdio MCP commands and verify Mash help (10 seconds per client).
        #[arg(long, requires = "installation")]
        probe: bool,
        /// Report scoped retained-history and provider scan facts without proving completeness.
        #[arg(long)]
        coverage: bool,
        #[command(flatten)]
        scope: Box<crate::core::coverage::Scope>,
        /// Kept for installed clients. Status always includes the configured service.
        #[arg(long, hide = true)]
        shared: bool,
    },
    /// Examine this machine and say what is wrong and how to repair it.
    #[command(long_about = concat!(
        "Examine this machine and say what is wrong and how to repair it.\n\n",
        "Reads the configuration, service readiness, pending uploads, the watcher, ",
        "running Mash processes and agent integrations, and reports each as ",
        "ok, warning or problem with its cause and the command that repairs it. ",
        "Changes nothing: it never indexes, migrates, downloads or restarts. ",
        "Exits 1 when it finds a problem.",
    ))]
    Doctor,
    /// Remove one chat and its derived search rows.
    Forget { id: String },
    /// Run one read-only query over canonical history in the Mash service.
    ///
    /// Use --request for the typed contract (target, filter, `group_by`, order,
    /// limit) or --sql for a read-only SQL query. Logical views are `sources`,
    /// `chats`, `messages`, `turns`, `tool_calls`, `sessions`, `activity_spans`,
    /// `coverage`, `references`, `memories`, `evidence`,
    /// `memory_records`, `memory_events`, `memory_links`, the service's log
    /// of history reads, `usage` and `usage_results`, the reads of saved
    /// memory in it, `memory_reads` and `memory_misses`, and the notes of
    /// annotated chats, `annotations`, `annotation_facts` and `annotation_runs`.
    Query(analytics::Query),
    /// Export this machine's canonical history to a new private directory.
    Export { directory: PathBuf },
    /// Import an archive into a newly configured machine and rebuild its search data.
    Import { directory: PathBuf },
    /// Manage semantic retrieval models.
    Models {
        #[command(subcommand)]
        command: ModelsCommand,
    },
    /// Start or stop the Mash service this computer runs in containers.
    Services {
        #[command(subcommand)]
        command: ServicesCommand,
    },
    /// Install or remove the Mash Insights runtime of the Mash service this computer runs.
    Insights {
        #[command(subcommand)]
        command: InsightsCommand,
    },
    /// Remove what Mash created on this machine; without --yes, only list it.
    #[command(long_about = concat!(
        "Remove what Mash created on this machine; without --yes, only list it.\n\n",
        "With --yes, removes Mash-managed user services, agent connections, pending ",
        "uploads, client state, downloaded models, configuration and saved tokens. ",
        "The Mash service retains uploaded history in its own data: Compose volumes for a container service, `~/.mash/service/native/data` for a native one. ",
        "Agent histories, unrelated files and the executable remain in place. ",
        "The final instruction explains how to remove the executable. ",
        "Exits 1 when a step fails. Rerun with the same flags to retry what is left.",
    ))]
    Uninstall {
        /// Carry out the removal. Without it nothing changes.
        #[arg(short = 'y', long)]
        yes: bool,
    },
    /// Turn off, turn on, or clear the local log of every command and tool call.
    Usage {
        #[command(subcommand)]
        command: usage::UsageCommand,
    },
    /// Serve search tools over the stdio MCP protocol.
    Mcp {
        /// Offer only the eight tools that find and read history and memories,
        /// for a model with little context to spare. Nothing that writes,
        /// indexes or maintains is offered.
        #[arg(long)]
        lean: bool,
    },
    /// Serve the dashboard (history is read-only; service management is opt-in).
    #[command(args_conflicts_with_subcommands = true)]
    Dash {
        #[command(subcommand)]
        command: Option<DashCommand>,
        /// Address to listen on; loopback by default.
        #[arg(long, value_name = "ADDRESS", default_value = "127.0.0.1:8790")]
        listen: std::net::SocketAddr,
        /// Another name browsers use for this dashboard, such as the HTTPS name a
        /// reverse proxy or `tailscale serve` gives it; repeatable. Requires
        /// --access-token-env.
        #[arg(long, value_name = "HOST")]
        allow_host: Vec<String>,
        /// Environment variable holding a token of at least 32 characters that
        /// every visitor signs in with.
        #[arg(long, value_name = "NAME")]
        access_token_env: Option<String>,
        /// Explicit service inventory and authentication (TOML). Enables fleet management.
        #[arg(long, value_name = "PATH")]
        services_config: Option<PathBuf>,
        /// Shared machine/service inventory used by mash-fleet (TOML).
        #[arg(long, value_name = "PATH", conflicts_with = "services_config")]
        fleet_config: Option<PathBuf>,
        /// This dashboard's machine ID; defaults to the inventory controller.
        #[arg(long, requires = "fleet_config")]
        fleet_node: Option<String>,
    },
}
