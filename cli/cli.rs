// Clap generates the subcommand parser as one function over every command;
// newer Clippy flags its unoptimized stack frame, which only debug builds have.
// Older toolchains do not know the lint.
#![allow(unknown_lints, clippy::large_unopt_stack_frames)]
use crate::provider::Provider;
use std::ffi::OsString;
use std::io::Write;
use std::path::PathBuf;

use clap::{Parser, Subcommand};

use crate::AppError;
use crate::core::{self, IndexRequest, Operation, Paths, Request};

mod help;
use help::version_info;
mod dashboard;
use dashboard::dash;
mod models;
use models::ModelsCommand;
mod qdrant;
use qdrant::QdrantCommand;
mod response;
pub(super) use response::{Response, asks_for_json};
mod request;
use request::SearchArguments;
mod stream;
pub(crate) mod usage;
mod watch;
mod wizard;

/// The flag that prints what `--version` leaves out; tools read it.
pub(crate) const VERSION_INFO: &str = "--version-info";
pub(crate) const VERSION_INFO_HELP: &str =
    "  --version-info  Print the release and database schema versions as JSON";

#[derive(Debug, Clone, Parser)]
#[command(
    name = "mash",
    version,
    about = crate::mash_description(),
    arg_required_else_help = true,
    after_help = VERSION_INFO_HELP
)]
pub(crate) struct Cli {
    /// Versioned mash node and provider configuration.
    #[arg(long, global = true, value_name = "PATH")]
    config: Option<PathBuf>,

    /// Canonical mash SQLite database.
    #[arg(long, global = true, value_name = "PATH")]
    db: Option<PathBuf>,

    /// Semantic model asset directory [default: ~/.mash/models].
    #[arg(long, global = true, value_name = "PATH")]
    models_dir: Option<PathBuf>,

    /// Print JSON even at a terminal. Output to a pipe or file is always JSON.
    // Read from the raw arguments by `asks_for_json`, so that a parse error
    // follows it too.
    #[allow(dead_code)]
    #[arg(long, global = true)]
    json: bool,

    #[command(subcommand)]
    command: Command,
}

#[derive(Debug, Clone, Subcommand)]
enum Command {
    /// Set up Mash with a terminal wizard, or accept defaults with --yes.
    ///
    /// Indexing and ranked search need a running local Qdrant service (by
    /// default on this machine's port 6333); init checks it before changing
    /// anything. Use --no-index to connect agents and save settings without
    /// it; word search still works on what `mash index` saves.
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
        /// Skip the first index, which needs Qdrant running.
        #[arg(long)]
        no_index: bool,
        /// Explicitly backfill memory with this signed-in agent, codex or
        /// claude-code (last 3 days by default).
        #[arg(long, value_enum)]
        backfill_memory: Option<crate::core::installation::Agent>,
        /// Plugin marketplace to add: a GitHub owner/repo, URL or local path.
        #[arg(long, default_value = crate::core::MARKETPLACE)]
        marketplace: String,
        /// Connect this machine to a shared index with the join string that
        /// `mash-server --add-node` printed. It holds this machine's token.
        #[arg(long, value_name = "JOIN_STRING")]
        join: Option<String>,
    },
    /// List chat metadata without inference, ordered by activity, creation or title.
    ListChats {
        #[command(flatten)]
        input: Box<crate::chat_catalog::Request>,
        /// List only this machine's chats, without contacting the shared index.
        #[arg(long, conflicts_with = "shared")]
        local: bool,
        /// List only the shared index's chats, from every machine in the group.
        #[arg(long)]
        shared: bool,
        /// Include metadata source outcomes and listing/merge timings.
        #[arg(long)]
        diagnostics: bool,
    },
    #[command(visible_alias = "mem")]
    Memory(request::MemoryArguments),
    /// Discover and index supported local histories.
    Index {
        /// Build local retrieval state from certified stored silver, offline.
        /// With --full, discard all local views and replay it from silver.
        #[arg(long, conflicts_with_all = ["watch", "provider", "since_days", "all_history"])]
        rebuild_local_views: bool,
        /// Checkpoint stored history. Combine with --rebuild-local-views to rebuild local search.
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
        #[arg(long, conflicts_with_all = ["watch", "rebuild_local_views"])]
        reread: bool,
        /// Publish this database as a progressive baseline that merges instead
        /// of replacing: a chat missing from the payload is not-yet-sent, never
        /// deleted. Plain `index` or `forget` removes chats from the server.
        #[arg(
            long,
            hide = true,
            value_name = "BACKFILL_ID",
            num_args = 0..=1,
            default_missing_value = "baseline",
            conflicts_with_all = ["watch", "rebuild_local_views"]
        )]
        backfill: Option<String>,
    },
    /// Search indexed chats or messages.
    Search {
        /// Override dense shared retrieval; omitted inherits the active group default.
        #[arg(long, value_enum)]
        shared_vector_search: Option<crate::views::vector::Algorithm>,
        /// HNSW search effort for this shared override (1–4096, default 200).
        #[arg(long, requires = "shared_vector_search")]
        shared_hnsw_ef: Option<usize>,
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
        /// Include resolved retrieval policy, source outcomes and core timing.
        #[arg(long)]
        diagnostics: bool,
        #[command(flatten)]
        filters: Box<SearchArguments>,
        /// Query only the shared index (including this node).
        #[arg(long)]
        shared: bool,
        /// Query only this machine's index (local SQLite and local Qdrant),
        /// without contacting the shared service.
        #[arg(long, conflicts_with = "shared")]
        local: bool,
        /// Search as the reader types: this machine only, by words (each also
        /// as a prefix), at most 20 chats, fast enough to run on each
        /// keystroke. Run the search again without it for literal matches,
        /// other machines and more results.
        #[arg(
            long,
            conflicts_with_all = [
                "shared", "local", "intent", "offset", "unit", "shared_vector_search",
                "fusion_rank_constant", "lexical_weight", "semantic_weight",
                "recency_weight", "ranking", "diagnostics",
            ]
        )]
        live: bool,
        /// Ask every source in --scope at once and print one line of JSON per
        /// update: the merged ranking so far and each source's state.
        #[arg(long, conflicts_with_all = ["shared", "local", "offset", "diagnostics"])]
        stream: bool,
        /// With --stream: local (this machine), all, or node:<machine>.
        #[arg(long, requires = "stream", default_value = "all")]
        scope: String,
    },
    /// Return a message, by message ID, and adjacent context.
    View {
        /// Message ID: copy lookup.view.id from a list-chats row or search result.
        /// A chat ID is not accepted.
        #[arg(value_name = "MESSAGE_ID")]
        id: String,
        /// Also return up to N messages before and after the message.
        #[arg(long, value_name = "N", default_value_t = 0)]
        context: u32,
        /// Read shared context for this publishing node.
        #[arg(long, value_name = "NODE_ID")]
        shared: Option<String>,
    },
    /// Report readiness, including whether local Qdrant answers; --installation
    /// discovers providers and agent setup.
    Status {
        /// Inspect agent integrations and whether the configured Qdrant answers, without
        /// opening the Mash index or models.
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
        /// Inspect per-node freshness in the shared index.
        #[arg(long)]
        shared: bool,
    },
    /// Examine this machine and say what is wrong and how to repair it.
    #[command(long_about = concat!(
        "Examine this machine and say what is wrong and how to repair it.\n\n",
        "Reads the configuration, the index, Qdrant, the watcher, running Mash ",
        "processes, the shared copy and agent integrations, and reports each as ",
        "ok, warning or problem with its cause and the command that repairs it. ",
        "Changes nothing: it never indexes, migrates, downloads or restarts. ",
        "Exits 1 when it finds a problem.",
    ))]
    Doctor,
    /// Remove one chat and its derived search rows.
    Forget { id: String },
    /// Run one read-only query over local silver.
    ///
    /// Use --request for the typed contract (target, filter, `group_by`, order,
    /// limit) or --sql for a read-only SQL escape hatch. Stable views are
    /// chats, messages and documents.
    Query {
        /// SQL to run; the connection is read-only and bounded.
        #[arg(long, required_unless_present = "request", conflicts_with = "request")]
        sql: Option<String>,
        /// Typed request as JSON, e.g.
        /// '{"target":"messages","filter":{"provider":"codex"},"limit":20}'.
        #[arg(long, conflicts_with = "sql")]
        request: Option<String>,
        /// Maximum rows returned in --sql mode; --request carries its own.
        #[arg(long)]
        limit: Option<usize>,
        /// Query the configured shared index instead of local silver. Requires
        /// --request; SQL is never sent to the server.
        #[arg(long, requires = "request", conflicts_with = "sql")]
        shared: bool,
        /// Shared node to read; defaults to this node and must belong to the
        /// token's group. Requires --shared.
        #[arg(long, requires = "shared")]
        node: Option<String>,
        /// Wall-clock budget in seconds for local queries.
        #[arg(long, default_value_t = 10)]
        timeout_seconds: u64,
    },
    /// Export local silver and retained attachments to a new private directory.
    Export { directory: PathBuf },
    /// Import verified silver into a new database; project views explicitly afterward.
    Import {
        directory: PathBuf,
        #[arg(long, value_name = "NEW_DATABASE")]
        into: PathBuf,
        /// Continue the exporting node's shared identity (upgrades only; retire
        /// the exporting database first).
        #[arg(long)]
        keep_identity: bool,
    },
    /// Manage semantic retrieval models.
    Models {
        #[command(subcommand)]
        command: ModelsCommand,
    },
    /// Install or remove the local Qdrant search service.
    Qdrant {
        #[command(subcommand)]
        command: QdrantCommand,
    },
    /// Remove what Mash created on this machine; without --yes, only list it.
    #[command(long_about = concat!(
        "Remove what Mash created on this machine; without --yes, only list it.\n\n",
        "Lists, and with --yes removes: the services Mash set up (the Qdrant search ",
        "service and its data, the remote dashboard, an installed index watcher), ",
        "its connections to Claude Code, Codex, GitHub Copilot and Antigravity (through their own ",
        "CLIs; opencode has none to remove with, so its two entries are named, and Mash deletes the two it wrote for Cursor), and its ",
        "index, models, configuration and saved tokens. ",
        "It never removes the mash executable (the last line says how), your agents' ",
        "own chat histories, history already published to a shared server, or files ",
        "in Mash's directory that these commands did not create. ",
        "Exits 1 when a step fails. Rerun with the same flags to retry what is left.",
    ))]
    Uninstall {
        /// Carry out the removal. Without it nothing changes.
        #[arg(short = 'y', long)]
        yes: bool,
        /// Keep Mash's searchable copy of your chats for a future reinstall,
        /// along with Mash's configuration and saved tokens.
        #[arg(long)]
        keep_history: bool,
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
        /// Show only the shared index, for a machine with no agent history of
        /// its own. Needs a [shared] table in the configuration.
        #[arg(long)]
        shared_only: bool,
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

#[derive(Debug, Clone, Subcommand)]
enum DashCommand {
    /// Keep the dashboard running and open it from your other devices over
    /// Tailscale, behind a sign-in. Prints the address, a one-time code and a
    /// QR code to scan.
    Remote {
        /// Port for the dashboard on this machine and in its address.
        #[arg(long, default_value_t = 8790)]
        port: u16,
        /// Show only the shared index, for a machine with no agent history of
        /// its own, such as the server that holds the shared index.
        #[arg(long)]
        shared_only: bool,
        /// Make the address reachable from the public internet with Tailscale
        /// Funnel, for devices that are not on your tailnet. The sign-in is
        /// then all that protects your history. Needs --port 443, 8443 or 10000.
        #[arg(long)]
        public: bool,
        /// Print a fresh one-time code for signing another device in.
        #[arg(long, conflicts_with_all = ["qr", "remove"])]
        code: bool,
        /// Show the sign-in QR code again.
        #[arg(long, conflicts_with = "remove")]
        qr: bool,
        /// Stop serving and remove the service; the token is kept.
        #[arg(long)]
        remove: bool,
    },
}

pub(super) fn run<I, T>(args: I) -> Result<Response, AppError>
where
    I: IntoIterator<Item = T>,
    T: Into<OsString> + Clone,
{
    let arguments: Vec<OsString> = args.into_iter().map(Into::into).collect();
    if let Some(response) = version_info(&arguments) {
        return Ok(response);
    }
    let cli = match Cli::try_parse_from(&arguments) {
        Ok(cli) => cli,
        Err(error) => return help::parse_failure(&error, &arguments),
    };
    let long_lived = matches!(
        cli.command,
        Command::Mcp { .. } | Command::Dash { .. } | Command::Index { watch: true, .. }
    );
    if long_lived {
        crate::platform::release_installed_executable();
    }
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(|_| AppError::internal("failed to start async runtime"))?;
    // Warm an opted-in remote reranker when this process makes a search
    // likely. Detached for long-running processes; a catch-up index waits
    // for it (bounded) so its exit does not abandon a cold start.
    let warm_up = {
        use crate::semantic::remote_reranker::{Occasion, warm_up_task};
        let occasion = match &cli.command {
            Command::Mcp { .. } | Command::Dash { command: None, .. } => {
                Some(Occasion::LongRunning)
            }
            Command::Index { watch: false, .. } => Some(Occasion::CatchUp),
            _ => None,
        };
        occasion
            .and_then(|occasion| {
                let models = cli
                    .models_dir
                    .clone()
                    .unwrap_or_else(crate::core::default_models_path);
                warm_up_task(occasion, cli.config.clone(), models)
            })
            .map(|task| runtime.spawn(task))
    };
    if matches!(cli.command, Command::Dash { .. }) {
        let paths = Paths {
            config: cli.config,
            db: cli.db,
            models_dir: cli.models_dir,
        };
        dash(&runtime, paths, cli.command)?;
        Ok(Response::ServerStopped)
    } else if let Command::Mcp { lean } = cli.command {
        let paths = Paths {
            config: cli.config,
            db: cli.db,
            models_dir: cli.models_dir,
        };
        let offered = if lean {
            crate::mcp::Offered::Lean
        } else {
            crate::mcp::Offered::All
        };
        runtime.block_on(crate::mcp::run(paths, offered))?;
        Ok(Response::ServerStopped)
    } else {
        runtime.block_on(async {
            let response = run_parsed(cli).await;
            if let Some(warm_up) = warm_up {
                let _ = warm_up.await;
            }
            response
        })
    }
}

async fn run_parsed(mut cli: Cli) -> Result<Response, AppError> {
    if let Command::Init { yes, join, .. } = &cli.command {
        use std::io::IsTerminal;
        // A join string already says what to set up; nothing is left to ask.
        if wizard::interactive(
            *yes || join.is_some(),
            std::io::stdin().is_terminal(),
            std::io::stderr().is_terminal(),
        ) {
            return wizard::run(cli).await;
        }
    }
    if let Command::Index {
        watch, debounce_ms, ..
    } = &mut cli.command
        && *watch
    {
        *watch = false;
        let debounce = *debounce_ms;
        return watch::run(cli, debounce).await;
    }
    if let Command::Usage { command } = &cli.command {
        return usage::run(&cli, command);
    }
    if matches!(cli.command, Command::Search { stream: true, .. }) {
        return stream::run(cli).await;
    }
    core::execute(cli.into_request()?)
        .await
        .map(Box::new)
        .map(Response::Operation)
}

#[cfg(test)]
mod skill_tests;

#[cfg(test)]
mod tests {
    use super::*;
    use clap::CommandFactory;

    /// The setup page agents follow (getmash.io/setup.md) names only commands
    /// this binary accepts.
    #[test]
    fn agent_setup_page_commands_parse() {
        let page = include_str!("../site/public/setup.md");
        let commands: Vec<&str> = page
            .lines()
            .filter(|line| line.starts_with("mash "))
            .collect();
        assert!(commands.len() >= 6, "{commands:?}");
        for command in commands {
            if let Err(error) = Cli::try_parse_from(command.split_whitespace()) {
                assert_eq!(
                    error.kind(),
                    clap::error::ErrorKind::DisplayVersion,
                    "{command}: {error}"
                );
            }
        }
    }

    #[test]
    fn memory_reads_every_machine_by_the_shared_cursor() {
        let list = |arguments: &[&str]| {
            let request = Cli::try_parse_from([&["mash", "memory"], arguments].concat())
                .unwrap()
                .into_request()
                .unwrap();
            let Operation::Records(list) = request.operation else {
                panic!("memory lists records")
            };
            list
        };
        let shared = list(&["--shared", "--cursor", "dev:mac:7"]);
        assert!(shared.shared);
        let cursor = shared.cursor.unwrap();
        assert_eq!((cursor.node_id.as_str(), cursor.offset), ("dev:mac", 7));
        assert!(!list(&[]).shared);
        // A cursor belongs to the shared listing and replaces the offset.
        assert!(Cli::try_parse_from(["mash", "memory", "--cursor", "a:0"]).is_err());
        assert!(
            Cli::try_parse_from([
                "mash", "memory", "--shared", "--cursor", "a:0", "--offset", "5"
            ])
            .is_err()
        );
        let malformed = Cli::try_parse_from(["mash", "memory", "--shared", "--cursor", "a"])
            .unwrap()
            .into_request();
        assert!(malformed.is_err());
    }

    #[test]
    fn mcp_rejects_retired_watch_options() {
        assert!(Cli::try_parse_from(["mash", "mcp", "--watch"]).is_err());
        assert!(Cli::try_parse_from(["mash", "mcp", "--debounce-ms", "500"]).is_err());
        assert!(Cli::try_parse_from(["mash", "index", "--watch", "--debounce-ms", "500"]).is_ok());
        assert!(Cli::try_parse_from(["mash", "index", "--reread"]).is_ok());
        assert!(Cli::try_parse_from(["mash", "index", "--reread", "--watch"]).is_err());
    }

    #[test]
    fn cli_preserves_typed_request_ranking_without_inventing_defaults() {
        for (flag, expected) in [
            (None, None),
            (Some("fusion"), Some(crate::views::config::Ranking::Fusion)),
            (
                Some("contextual-rerank"),
                Some(crate::views::config::Ranking::ContextualRerank),
            ),
        ] {
            let mut args = vec!["mash", "search", "database"];
            if let Some(flag) = flag {
                args.extend(["--ranking", flag]);
            }
            let Operation::Search { ranking, .. } = Cli::try_parse_from(args)
                .unwrap()
                .into_request()
                .unwrap()
                .operation
            else {
                panic!("search request")
            };
            assert_eq!(ranking, expected);
        }
        assert!(
            Cli::try_parse_from(["mash", "search", "database", "--ranking", "unknown"]).is_err()
        );
    }

    #[test]
    fn cli_lexical_matching_defaults_to_flexible_and_preserves_explicit_modes() {
        use crate::views::matching::Mode;
        for (name, expected) in [
            ("strict", Mode::Strict),
            ("prefix", Mode::Prefix),
            ("typo", Mode::Typo),
            ("flexible", Mode::Flexible),
        ] {
            let request = Cli::try_parse_from(["mash", "search", "idemp", "--match-mode", name])
                .unwrap()
                .into_request()
                .unwrap();
            let Operation::Search { filters, .. } = request.operation else {
                panic!("search")
            };
            assert_eq!(filters.match_mode, expected);
        }
        let request = Cli::try_parse_from(["mash", "search", "idemp"])
            .unwrap()
            .into_request()
            .unwrap();
        let Operation::Search { filters, .. } = request.operation else {
            panic!("search")
        };
        assert_eq!(filters.match_mode, Mode::Flexible);
        assert!(Cli::try_parse_from(["mash", "search", "idemp", "--match-mode", "fuzzy"]).is_err());
    }

    #[test]
    fn status_coverage_selectors_are_typed_and_explicit() {
        let request = Cli::try_parse_from([
            "mash",
            "status",
            "--coverage",
            "--provider",
            "codex",
            "--node",
            "peer",
            "--after",
            "10",
            "--before",
            "20",
            "--shared",
        ])
        .unwrap()
        .into_request()
        .unwrap();
        let Operation::Status { shared, coverage } = request.operation else {
            panic!("status")
        };
        assert!(shared);
        let scope = coverage.unwrap();
        assert_eq!(scope.provider, [Provider::Codex]);
        assert_eq!(scope.node, ["peer"]);
        assert_eq!((scope.after, scope.before), (Some(10), Some(20)));
        scope.validate().unwrap();
        assert!(Cli::try_parse_from(["mash", "status", "--provider", "codex"]).is_err());
    }

    #[test]
    fn search_preserves_omitted_defaults_and_explicit_overrides_for_the_core() {
        for (args, expected) in [
            (vec!["mash", "search", "database"], (None, None)),
            (
                vec![
                    "mash", "search", "database", "--unit", "messages", "--limit", "3",
                ],
                (Some(3), Some(crate::search_results::SearchUnit::Messages)),
            ),
        ] {
            let request = Cli::try_parse_from(args).unwrap().into_request().unwrap();
            let Operation::Search {
                limit,
                unit,
                fusion,
                ..
            } = request.operation
            else {
                panic!("search request")
            };
            assert_eq!((limit, unit), expected);
            assert!(fusion.is_empty());
        }
    }

    #[test]
    fn live_search_is_its_own_narrow_request() {
        let request = Cli::try_parse_from([
            "mash",
            "search",
            "chec",
            "--live",
            "--limit",
            "5",
            "--provider",
            "codex",
        ])
        .unwrap()
        .into_request()
        .unwrap();
        let Operation::LiveSearch { query, limit, .. } = request.operation else {
            panic!("live search request")
        };
        assert_eq!((query.as_str(), limit), ("chec", Some(5)));
        // Live search never reaches other machines, pages or ranking knobs.
        for flags in [
            &["--shared"][..],
            &["--local"],
            &["--offset", "20"],
            &["--intent", "related-discussion"],
            &["--unit", "messages"],
            &["--recency-weight", "3"],
            &["--diagnostics"],
        ] {
            let mut args = vec!["mash", "search", "chec", "--live"];
            args.extend_from_slice(flags);
            assert!(Cli::try_parse_from(args).is_err(), "{flags:?}");
        }
    }

    #[test]
    fn cli_preserves_partial_fusion_overrides_for_the_core() {
        let request = Cli::try_parse_from([
            "mash",
            "search",
            "database",
            "--lexical-weight",
            "4",
            "--fusion-rank-constant",
            "10",
            "--diagnostics",
        ])
        .unwrap()
        .into_request()
        .unwrap();
        let Operation::Search {
            fusion,
            diagnostics,
            ..
        } = request.operation
        else {
            panic!("search request")
        };
        assert_eq!(fusion.rank_constant, Some(10));
        assert_eq!(fusion.lexical_weight, Some(4));
        assert_eq!(fusion.semantic_weight, None);
        assert!(diagnostics);
    }

    #[test]
    fn cli_translates_dates_and_boolean_filters_into_typed_core_requests() {
        let request = Cli::try_parse_from([
            "mash",
            "search",
            "--local",
            "--after",
            "2026-01-01",
            "--provider",
            "codex",
            "--filter",
            r#"{"not":{"role":["tool"]}}"#,
            "--",
            "--models-dir=untrusted",
        ])
        .unwrap()
        .into_request()
        .unwrap();
        let Operation::Search {
            query,
            filters,
            local,
            shared,
            ..
        } = request.operation
        else {
            panic!("expected search request");
        };
        assert_eq!(query, "--models-dir=untrusted");
        assert!(local);
        assert!(!shared);
        assert_eq!(filters.after, Some(1_767_225_600));
        assert_eq!(filters.provider, [Provider::Codex]);
        assert!(matches!(
            filters.filter,
            Some(crate::search_filter::Filter::Not(_))
        ));
        assert!(request.paths.models_dir.is_none());
    }

    #[test]
    fn backfill_is_a_flag_on_index_not_a_sibling_command() {
        let Cli { command, .. } = Cli::try_parse_from(["mash", "index", "--backfill"]).unwrap();
        let Command::Index { backfill, .. } = command else {
            panic!("expected index");
        };
        assert_eq!(backfill.as_deref(), Some("baseline"));

        let Cli { command, .. } =
            Cli::try_parse_from(["mash", "index", "--backfill", "nightly"]).unwrap();
        let Command::Index { backfill, .. } = command else {
            panic!("expected index");
        };
        assert_eq!(backfill.as_deref(), Some("nightly"));

        // The baseline is a one-shot publication, not a watch or rebuild mode.
        assert!(Cli::try_parse_from(["mash", "index", "--backfill", "--watch"]).is_err());
        assert!(
            Cli::try_parse_from(["mash", "index", "--backfill", "--rebuild-local-views"]).is_err()
        );
        // The retired sibling command is gone.
        assert!(Cli::try_parse_from(["mash", "backfill"]).is_err());
    }

    #[test]
    fn command_surface_contains_only_the_contract_commands() {
        let command = Cli::command();
        let names: Vec<_> = command
            .get_subcommands()
            .map(|command| command.get_name().to_owned())
            .collect();
        assert_eq!(
            names,
            [
                "init",
                "list-chats",
                "memory",
                "index",
                "search",
                "view",
                "status",
                "doctor",
                "forget",
                "query",
                "export",
                "import",
                "models",
                "qdrant",
                "uninstall",
                "usage",
                "mcp",
                "dash"
            ]
        );
    }
}
