// Clap generates the subcommand parser as one function over every command;
// newer Clippy flags its unoptimized stack frame, which only debug builds have.
// Older toolchains do not know the lint.
#![allow(unknown_lints, clippy::large_unopt_stack_frames)]
use std::ffi::OsString;
use std::io::Write;
use std::path::PathBuf;

use clap::{Parser, Subcommand};

use crate::AppError;
use crate::core::{self, IndexRequest, Operation, Paths, Request};

mod analytics;
mod connectors;
mod help;
use help::version_info;
mod dashboard;
use dashboard::dash;
mod models;
use models::ModelsCommand;
mod services;
use services::ServicesCommand;
mod response;
pub(super) use response::{Response, asks_for_json};
mod request;
use request::SearchArguments;
mod stream;
pub(crate) mod usage;
mod watch;
mod wizard;

/// The flag that prints what `--version` leaves out; tools read it.
pub(crate) use mash_model::build::{VERSION_INFO, VERSION_INFO_HELP};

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

mod commands;
use commands::Command;

#[derive(Debug, Clone, Subcommand)]
enum DashCommand {
    /// Keep the dashboard running and open it from your other devices over
    /// Tailscale, behind a sign-in. Prints the address, a one-time code and a
    /// QR code to scan.
    Remote {
        /// Port for the dashboard on this machine and in its address.
        #[arg(long, default_value_t = 8790)]
        port: u16,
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
            // A front reads no configuration: its back end warms up.
            Command::Mcp { .. } if !crate::mcp::front::is_back_end() => None,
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
            models_dir: cli.models_dir,
        };
        dash(&runtime, paths, cli.command)?;
        Ok(Response::ServerStopped)
    } else if let Command::Mcp { lean } = cli.command {
        let paths = Paths {
            config: cli.config,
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
        return usage::run(&cli, command).await;
    }
    if let Command::Connectors { command } = &cli.command {
        return command.clone().run(cli.paths()).await;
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
    use crate::provider::Provider;
    use clap::CommandFactory;

    /// The setup page agents follow (ragabond.ai/setup.md) names only commands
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
    fn index_accepts_repeatable_connector_ids_for_the_watcher() {
        let request = Cli::try_parse_from([
            "mash",
            "index",
            "--watch",
            "--connector",
            "reference",
            "--connector",
            "codex",
        ])
        .unwrap()
        .into_request()
        .unwrap();
        let Operation::Index(index) = request.operation else {
            panic!("index request");
        };
        assert_eq!(index.connector, ["reference", "codex"]);
        assert!(
            Cli::try_parse_from([
                "mash",
                "index",
                "--connector",
                "codex",
                "--provider",
                "codex"
            ])
            .is_err()
        );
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
        let Operation::Status { coverage, .. } = request.operation else {
            panic!("status")
        };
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
        let directory = tempfile::tempdir().unwrap();
        let configuration = directory.path().join("node.toml");
        std::fs::write(&configuration, "version=1\nproviders={}\n[server]\napi_url='http://127.0.0.1:8787'\ngroup_id='personal'\nnode_id='desktop'\ntoken_env='MASH_TEST_NODE_TOKEN'\n").unwrap();
        let request = Cli::try_parse_from([
            "mash",
            "--config",
            configuration.to_str().unwrap(),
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
        let Operation::Search { query, filters, .. } = request.operation else {
            panic!("expected search request");
        };
        assert_eq!(query, "--models-dir=untrusted");
        assert_eq!(filters.node, ["desktop"]);
        assert_eq!(filters.after, Some(1_767_225_600));
        assert_eq!(filters.provider, [Provider::Codex]);
        assert!(matches!(
            filters.filter,
            Some(crate::search_filter::Filter::Not(_))
        ));
        assert!(request.paths.models_dir.is_none());
    }

    #[test]
    fn vector_overrides_parse_validate_and_remain_request_scoped() {
        use crate::views::vector::Search;
        for (arguments, expected) in [
            (vec![], None),
            (vec!["--vector-search", "exact"], Some(Search::Exact {})),
            (
                vec!["--vector-search", "hnsw"],
                Some(Search::Hnsw { ef_runtime: 200 }),
            ),
            (
                vec!["--vector-search", "hnsw", "--hnsw-ef", "80"],
                Some(Search::Hnsw { ef_runtime: 80 }),
            ),
        ] {
            let args = [
                &["mash", "search", "cache", "--intent", "related-discussion"][..],
                &arguments,
            ]
            .concat();
            let request = Cli::try_parse_from(args).unwrap().into_request().unwrap();
            let Operation::Search { vector_search, .. } = request.operation else {
                panic!("search")
            };
            assert_eq!(vector_search, expected);
        }
        for arguments in [
            vec!["--vector-search", "exact", "--hnsw-ef", "80"],
            vec!["--vector-search", "hnsw", "--hnsw-ef", "0"],
            vec!["--vector-search", "hnsw", "--hnsw-ef", "4097"],
        ] {
            let args = [&["mash", "search", "cache"][..], &arguments].concat();
            assert!(Cli::try_parse_from(args).unwrap().into_request().is_err());
        }
        for arguments in [
            vec!["--hnsw-ef", "80"],
            vec!["--vector-search", "unknown"],
            vec!["--live", "--vector-search", "exact"],
        ] {
            let args = [&["mash", "search", "cache"][..], &arguments].concat();
            assert!(Cli::try_parse_from(args).is_err());
        }
    }

    /// Help is written out in full, so it is held to the measured figures
    /// the messages state (`core::host::sizes`).
    #[test]
    fn help_states_the_measured_download_and_disk_sizes() {
        use crate::core::host::sizes;
        let help = |path: &[&str]| {
            let mut command = Cli::command();
            let mut found = &mut command;
            for name in path {
                found = found.find_subcommand_mut(name).unwrap();
            }
            // One line, as the figures are wrapped across source lines.
            found
                .render_long_help()
                .to_string()
                .split_whitespace()
                .collect::<Vec<_>>()
                .join(" ")
        };
        let start = help(&["services", "start"]);
        assert!(start.contains(sizes::SERVICE_DOWNLOAD), "{start}");
        assert!(start.contains(sizes::SERVICE_DISK), "{start}");
        assert!(help(&["init"]).contains(sizes::SERVICE_DOWNLOAD));
        assert!(Cli::try_parse_from(["mash", "insights", "install"]).is_err());
        assert!(Cli::try_parse_from(["mash", "insights", "uninstall"]).is_err());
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
                "services",
                "connectors",
                "uninstall",
                "usage",
                "mcp",
                "dash"
            ]
        );
    }
}
