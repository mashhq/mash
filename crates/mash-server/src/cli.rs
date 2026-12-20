//! The `mash-server` program's process arguments, kept apart from the local
//! `mash` command line so that `mash` never links the service.
use std::ffi::OsString;
use std::io::{self, Write};
use std::path::PathBuf;

use clap::Parser;
use mash_model::build::{VERSION_INFO, VERSION_INFO_HELP};
use mash_model::output::{BROKEN_PIPE, write_json};
use mash_model::platform;
use serde::Serialize;

use crate::{self as server, AppError};

/// Runs the history service with the process arguments. `revision` is the
/// commit the program was built from, which the programs' own package
/// compiles in and hands over here.
#[must_use]
pub fn main_entry(revision: &'static str) -> i32 {
    mash_model::build::set_revision(revision);
    mash_search::observability::initialize();
    if let Some(code) = mash_search::semantic::remote_reranker::managed::entry(std::env::args_os())
    {
        return code;
    }
    match run(std::env::args_os()) {
        Ok(Some(Information::Help { help })) => write_text(&help),
        Ok(Some(response)) => write_json(&mut io::stdout(), &response).map_or_else(
            |error| {
                if error.code == BROKEN_PIPE {
                    0
                } else {
                    error.code
                }
            },
            |()| 0,
        ),
        Ok(None) => 0,
        Err(error) => {
            let _ = write_json(&mut io::stderr(), &error);
            error.code
        }
    }
}

fn write_text(text: &str) -> i32 {
    let mut stdout = io::stdout();
    match writeln!(stdout, "{}", text.trim_end()).and_then(|()| stdout.flush()) {
        Ok(()) => 0,
        Err(error) if error.kind() == io::ErrorKind::BrokenPipe => 0,
        Err(error) => {
            let error = AppError::io(error);
            let _ = write_json(&mut io::stderr(), &error);
            error.code
        }
    }
}

#[derive(Parser)]
// Independent explicit startup operations, not mutually exclusive states.
#[allow(clippy::struct_excessive_bools)]
#[command(
    name = "mash-server",
    version,
    about = "Mash history and search HTTP service",
    after_help = VERSION_INFO_HELP
)]
struct Arguments {
    /// Server configuration in TOML format.
    #[arg(
        long,
        value_name = "PATH",
        required_unless_present = "reranking_worker"
    )]
    server_config: Option<PathBuf>,
    /// Experimental. Serve search reranking for this machine at this address, for example
    /// 127.0.0.1:8000, instead of the history service. Uses Core ML on Apple
    /// Silicon, Windows ML or DirectML on supported Windows GPUs, and CPU
    /// elsewhere. It takes its token from MASH_RERANKING_TOKEN. Point a node's [reranking] at
    /// http://ADDRESS/rerank.
    // Help text, shown as written.
    #[allow(clippy::doc_markdown)]
    #[arg(
        long,
        value_name = "ADDRESS",
        conflicts_with_all = ["server_config", "api_url", "add_node", "retire_node", "add_admin", "revoke_admin", "replay_views", "activate_views", "activate_query", "activate_memory", "top_statements"]
    )]
    reranking_worker: Option<std::net::SocketAddr>,
    /// Semantic model asset directory; models are never downloaded here.
    #[arg(long, value_name = "PATH")]
    models_dir: Option<PathBuf>,
    /// Explicitly replace persisted shared group views settings from this TOML.
    #[arg(long)]
    activate_views: bool,
    /// Explicitly replace persisted shared group query defaults without indexing.
    #[arg(long)]
    activate_query: bool,
    /// Explicitly apply configured durable/cached/cold Qdrant placement.
    #[arg(long)]
    activate_memory: bool,
    /// Rebuild all shared views from shared history before serving.
    #[arg(long)]
    replay_views: bool,
    /// Delete a machine's stored history, then exit without serving.
    /// Stop the service before retiring the machine.
    #[arg(
        long,
        value_name = "GROUP/NODE",
        conflicts_with_all = ["replay_views", "activate_views", "activate_query", "activate_memory"]
    )]
    retire_node: Option<String>,
    /// Add a machine to this server and print a join string for it, then
    /// exit without serving. Needs --api-url. Restart the service afterwards.
    #[arg(
        long,
        value_name = "GROUP/NODE",
        conflicts_with_all = ["retire_node", "replay_views", "activate_views", "activate_query", "activate_memory"]
    )]
    add_node: Option<String>,
    /// The address other machines use to reach this server, written into the
    /// join string: an HTTPS name or a private-network address.
    #[arg(long, value_name = "URL", requires = "add_node")]
    api_url: Option<String>,
    /// Make an admin key named NAME and print it once, then exit without
    /// serving. A dashboard on any machine that holds it can add, remove and
    /// replace machines. Making one with an existing name replaces that key.
    #[arg(
        long,
        value_name = "NAME",
        conflicts_with_all = ["add_node", "retire_node", "revoke_admin", "replay_views", "activate_views", "activate_query", "activate_memory"]
    )]
    add_admin: Option<String>,
    /// Stop accepting the admin key named NAME, then exit without serving.
    #[arg(
        long,
        value_name = "NAME",
        conflicts_with_all = ["add_node", "retire_node", "replay_views", "activate_views", "activate_query", "activate_memory"]
    )]
    revoke_admin: Option<String>,
    /// Print the history database's statements that took it the most time,
    /// with PostgreSQL's normalized text, which is history, then exit
    /// without serving. Never migrates; runs beside a serving server.
    #[arg(
        long,
        value_name = "COUNT",
        num_args = 0..=1,
        default_missing_value = "20",
        conflicts_with_all = ["add_node", "retire_node", "add_admin", "revoke_admin", "replay_views", "activate_views", "activate_query", "activate_memory"]
    )]
    top_statements: Option<i64>,
    /// Check the live migration ledger against this build, then exit without
    /// serving or changing the database. Pending migrations require rehearsal
    /// on a disposable clone before deployment.
    #[arg(long, conflicts_with_all = ["reranking_worker", "top_statements", "add_node", "retire_node", "add_admin", "revoke_admin", "replay_views", "activate_views", "activate_query", "activate_memory"])]
    preflight_database: bool,
    /// Apply startup migrations to a disposable deployment clone, then exit.
    /// Refuses database names outside the deployment rehearsal namespace.
    #[arg(long, conflicts_with_all = ["preflight_database", "reranking_worker", "top_statements", "add_node", "retire_node", "add_admin", "revoke_admin", "replay_views", "activate_views", "activate_query", "activate_memory"])]
    rehearse_database: bool,
    /// Internal native rollout receipt; ordinary starts do not set it.
    #[arg(long, hide = true, conflicts_with_all = ["preflight_database", "rehearse_database", "reranking_worker", "top_statements", "add_node", "retire_node", "add_admin", "revoke_admin"])]
    deployment_gate: Option<PathBuf>,
}

#[derive(Serialize)]
#[serde(untagged)]
enum Information {
    InsightsOwnership {
        insights_ownership: platform::insights_ownership::Receipt,
    },
    Help {
        help: String,
    },
    Version {
        version: &'static str,
        postgres_schema: i64,
    },
}

fn run<I, T>(args: I) -> Result<Option<Information>, AppError>
where
    I: IntoIterator<Item = T>,
    T: Into<OsString> + Clone,
{
    let args: Vec<OsString> = args.into_iter().map(Into::into).collect();
    // Maintenance container only: fixed volume, no configurable host path and
    // no server startup. Extra arguments go through ordinary strict parsing.
    if args.len() == 2 && args[1] == "__insights-volume-ownership" {
        return platform::insights_ownership::run()
            .map(|receipt| {
                Some(Information::InsightsOwnership {
                    insights_ownership: receipt,
                })
            })
            .map_err(AppError::io);
    }
    if args.iter().skip(1).any(|argument| argument == VERSION_INFO) {
        return Ok(Some(Information::Version {
            version: env!("CARGO_PKG_VERSION"),
            postgres_schema: mash_protocol::POSTGRES_SCHEMA,
        }));
    }
    let args = match Arguments::try_parse_from(args) {
        Ok(args) => args,
        Err(error) => {
            return match error.kind() {
                clap::error::ErrorKind::DisplayHelp => Ok(Some(Information::Help {
                    help: error.to_string(),
                })),
                clap::error::ErrorKind::DisplayVersion => Ok(Some(Information::Help {
                    help: concat!("mash-server ", env!("CARGO_PKG_VERSION")).to_owned(),
                })),
                _ => Err(AppError::usage(error.to_string())),
            };
        }
    };
    platform::release_installed_executable();
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
        .map_err(|_| AppError::internal("failed to start async runtime"))?;
    let models = args
        .models_dir
        .unwrap_or_else(platform::default_models_path);
    if let Some(listen) = args.reranking_worker {
        runtime.block_on(mash_search::semantic::remote_reranker::worker::serve(
            listen, models,
        ))?;
        return Ok(None);
    }
    let server_config = args
        .server_config
        .ok_or_else(|| AppError::usage("--server-config is required"))?;
    if args.preflight_database {
        runtime.block_on(server::preflight_database(&server_config))?;
        return Ok(None);
    }
    if args.rehearse_database {
        runtime.block_on(server::rehearse_database(&server_config))?;
        return Ok(None);
    }
    if let Some(count) = args.top_statements {
        runtime.block_on(server::top_statements(&server_config, count))?;
        return Ok(None);
    }
    if let Some(node) = &args.retire_node {
        runtime.block_on(server::retire(&server_config, node))?;
        return Ok(None);
    }
    if let Some(name) = &args.add_admin {
        server::add_admin(&server_config, name)?;
        return Ok(None);
    }
    if let Some(name) = &args.revoke_admin {
        server::revoke_admin(&server_config, name)?;
        return Ok(None);
    }
    if let Some(node) = &args.add_node {
        let api_url = args.api_url.as_deref().ok_or_else(|| {
            AppError::usage(
                "--add-node needs --api-url, the address the new machine will use for this server",
            )
        })?;
        runtime.block_on(server::add_node(&server_config, node, api_url))?;
        return Ok(None);
    }
    runtime.block_on(server::run(
        &server_config,
        server::Activation {
            deployment_gate: args.deployment_gate,
            views: args.activate_views,
            query: args.activate_query,
            memory: args.activate_memory,
        },
        &models,
        args.replay_views,
    ))?;
    Ok(None)
}

#[cfg(test)]
mod preflight_tests {
    use super::Arguments;
    #[test]
    fn deployment_gate_cannot_be_used_with_database_operator_modes() {
        use clap::Parser;
        let base = [
            "mash-server",
            "--server-config",
            "server.toml",
            "--deployment-gate",
            "gate.json",
        ];
        assert!(
            Arguments::try_parse_from(base)
                .unwrap()
                .deployment_gate
                .is_some()
        );
        for operation in ["--preflight-database", "--rehearse-database"] {
            assert!(Arguments::try_parse_from(base.into_iter().chain([operation])).is_err());
        }
    }
    use clap::Parser;

    #[test]
    fn database_preflight_is_exclusive_with_startup_mutations() {
        let base = [
            "mash-server",
            "--server-config",
            "server.toml",
            "--preflight-database",
        ];
        assert!(Arguments::try_parse_from(base).unwrap().preflight_database);
        assert!(
            Arguments::try_parse_from(base.into_iter().chain(["--rehearse-database"])).is_err()
        );
        for operation in [
            "--activate-views",
            "--activate-query",
            "--activate-memory",
            "--replay-views",
        ] {
            assert!(Arguments::try_parse_from(base.into_iter().chain([operation])).is_err());
        }
        for operation in [
            "--add-node",
            "--retire-node",
            "--add-admin",
            "--revoke-admin",
            "--top-statements",
        ] {
            assert!(Arguments::try_parse_from(base.into_iter().chain([operation, "1"])).is_err());
        }
        assert!(Arguments::try_parse_from(["mash-server", "--preflight-database"]).is_err());
    }
}
