//! Process arguments for the canonical history service.
use std::ffi::OsString;
use std::path::PathBuf;

use clap::Parser;
use serde::Serialize;

use crate::{AppError, server};

#[derive(Parser)]
// Independent explicit startup operations, not mutually exclusive states.
#[allow(clippy::struct_excessive_bools)]
#[command(
    name = "mash-server",
    version,
    about = "Mash history and search HTTP service",
    after_help = crate::cli::VERSION_INFO_HELP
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
    /// 127.0.0.1:8000, instead of the shared index. Uses Core ML on Apple
    /// Silicon and the CPU elsewhere, and takes its token from
    /// MASH_RERANKING_TOKEN. Point a node's [reranking] at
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
    /// Rebuild all shared views from shared silver before serving.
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
}

#[derive(Serialize)]
#[serde(untagged)]
pub(super) enum Information {
    Help {
        help: String,
    },
    Version {
        version: &'static str,
        postgres_schema: i64,
    },
}

pub(super) fn run<I, T>(args: I) -> Result<Option<Information>, AppError>
where
    I: IntoIterator<Item = T>,
    T: Into<OsString> + Clone,
{
    let args: Vec<OsString> = args.into_iter().map(Into::into).collect();
    if args
        .iter()
        .skip(1)
        .any(|argument| argument == crate::cli::VERSION_INFO)
    {
        return Ok(Some(Information::Version {
            version: env!("CARGO_PKG_VERSION"),
            postgres_schema: mash_app::postgres_schema_version(),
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
    crate::platform::release_installed_executable();
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
        .map_err(|_| AppError::internal("failed to start async runtime"))?;
    let models = args
        .models_dir
        .unwrap_or_else(crate::core::default_models_path);
    if let Some(listen) = args.reranking_worker {
        runtime.block_on(crate::semantic::remote_reranker::worker::serve(
            listen, models,
        ))?;
        return Ok(None);
    }
    let server_config = args
        .server_config
        .ok_or_else(|| AppError::usage("--server-config is required"))?;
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
            views: args.activate_views,
            query: args.activate_query,
            memory: args.activate_memory,
        },
        &models,
        args.replay_views,
    ))?;
    Ok(None)
}
