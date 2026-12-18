//! What each program of a service without containers is given: the same
//! settings the Compose file passes its containers, with loopback addresses
//! in place of container names. Credentials go through the environment.
use super::super::annotation::NodeAssistant;
use super::super::files::{INSIGHTS_PORT, INSIGHTS_TOKEN, NATIVE_PORTS, setting};
use super::super::{GROUP, NODE, TOKEN};
use super::layout::Layout;
use super::owner::{Launch, Plan};
use super::release::Program;
use super::search::Search;
use super::state::{Child, Ports};
use crate::AppError;
use crate::platform::daemon::Signal;
use std::ffi::OsString;
use std::path::Path;

fn required<'a>(settings: &'a str, name: &str) -> Result<&'a str, AppError> {
    setting(settings, name).ok_or_else(|| {
        AppError::configuration(format!(
            "The service's settings file holds no {name}. Run `mash services start` to write it again; credentials and history are kept."
        ))
    })
}

fn port(settings: &str, name: &str) -> Result<u16, AppError> {
    required(settings, name)?.parse().map_err(|_| {
        AppError::configuration(format!(
            "{name} in the service's settings file is not a port number."
        ))
    })
}

/// The ports the settings name; the Insights runtime's only when
/// `insights` says the owner runs one.
pub(super) fn ports(settings: &str, insights: bool) -> Result<Ports, AppError> {
    let [postgres, qdrant, qdrant_grpc] = NATIVE_PORTS;
    Ok(Ports {
        server: port(settings, "MASH_PORT")?,
        postgres: port(settings, postgres)?,
        qdrant: port(settings, qdrant)?,
        qdrant_grpc: port(settings, qdrant_grpc)?,
        insights: if insights {
            Some(port(settings, INSIGHTS_PORT)?)
        } else {
            None
        },
    })
}

/// The variables of this user's environment the Insights runtime must not
/// see: they would point its Python at packages that are not its own.
pub(super) const PYTHON_VARIABLES: &[&str] = &["PYTHON", "VIRTUAL_ENV", "PIP_", "UV_", "CONDA_"];

/// The server's configuration: `deployment/compose/server.toml` with the
/// service's own address and data directory. With `insights` it names the
/// Insights runtime and the token that runtime asks for. With `annotation`,
/// the node's `[assistant]`, the service's gateway sends every model request
/// to that same service, model and key, and with its `annotate = true` the
/// service annotates this computer's chats with them, as the Compose stack's
/// does (`super::super::annotation`).
pub(super) fn server_config(
    layout: &Layout,
    settings: &str,
    insights: bool,
    search: &Search,
    annotation: Option<&NodeAssistant>,
) -> Result<String, AppError> {
    let address = required(settings, "MASH_BIND_ADDRESS")?;
    let listen = format!("{address}:{}", port(settings, "MASH_PORT")?);
    if listen.parse::<std::net::SocketAddr>().is_err() {
        return Err(AppError::configuration(format!(
            "MASH_BIND_ADDRESS in the service's settings file must be an IP address, and `{address}` is not one."
        )));
    }
    let data = layout.server();
    let data = data.to_str().ok_or_else(|| {
        AppError::configuration(format!(
            "{} cannot be written into the server's configuration: it is not UTF-8.",
            data.display()
        ))
    })?;
    let reports = layout.insights_data().join("reports");
    let reports = reports.to_str().ok_or_else(|| {
        AppError::configuration(format!(
            "{} cannot be written into the server's configuration: it is not UTF-8.",
            reports.display()
        ))
    })?;
    let insights = if insights {
        "insights_url_env = \"MASH_INSIGHTS_URL\"\ninsights_token_env = \"MASH_INSIGHTS_TOKEN\"\n"
    } else {
        ""
    };
    let annotation = annotation.map_or_else(String::new, NodeAssistant::native_table);
    Ok(format!(
        "# Written by the Mash service each time it starts.\n\
         version = 1\n\
         listen = \"{listen}\"\n\
         database_url_env = \"MASH_DATABASE_URL\"\n\
         analytics_database_url_env = \"MASH_ANALYTICS_DATABASE_URL\"\n\
         {insights}data_dir = {}\n\
         insights_reports_dir = {}\n\
         qdrant_url_env = \"MASH_QDRANT_URL\"\n\
         qdrant_grpc_url_env = \"MASH_QDRANT_GRPC_URL\"\n\
         qdrant_api_key_env = \"MASH_QDRANT_KEY\"\n\n\
         [[nodes]]\n\
         group_id = \"{GROUP}\"\n\
         node_id = \"{NODE}\"\n\
         token_env = \"{TOKEN}\"\n\n\
         {}{annotation}",
        toml::Value::String(data.to_owned()),
        toml::Value::String(reports.to_owned()),
        search.toml(),
    ))
}

/// The Insights runtime as the container image runs it, on a loopback
/// port and behind `token`, which only it and the server are given.
fn insights_launch(layout: &Layout, program: &Path, port: u16, token: &str) -> Launch {
    let data = layout.insights_data();
    let pair = |name: &str, value: String| (name.to_owned(), value);
    let path = |path: std::path::PathBuf| path.to_string_lossy().into_owned();
    Launch {
        child: Child::Insights,
        program: program.to_path_buf(),
        arguments: vec![
            "--serve".into(),
            format!("127.0.0.1:{port}").into(),
            "--reports-root".into(),
            data.join("reports").into(),
        ],
        once: Vec::new(),
        environment: vec![
            pair(INSIGHTS_TOKEN, token.to_owned()),
            pair("NUMBA_CACHE_DIR", path(data.join("numba"))),
            pair("OPENBLAS_NUM_THREADS", "2".to_owned()),
            pair("OMP_NUM_THREADS", "2".to_owned()),
            pair("MKL_NUM_THREADS", "2".to_owned()),
        ],
        without: PYTHON_VARIABLES,
        directory: data,
        port,
        stop: Signal::Terminate,
        grace: super::shutdown::INSIGHTS,
    }
}

/// How the owner starts and stops each program, in starting order.
/// `insights` is the installed Insights runtime's executable, when
/// `mash insights install` installed one.
#[expect(
    clippy::too_many_lines,
    reason = "one launch description for each program, read side by side"
)]
pub(super) fn plan(
    layout: &Layout,
    settings: &str,
    server: &Path,
    insights: Option<&Path>,
    search: &Search,
    once: &[OsString],
    version: &str,
) -> Result<Plan, AppError> {
    let gate_arguments = super::deployment::admission::arguments(layout)?;
    let ports = ports(settings, insights.is_some())?;
    let programs = layout.programs();
    let password = required(settings, "MASH_POSTGRES_PASSWORD")?;
    let reader = required(settings, "MASH_ANALYTICS_POSTGRES_PASSWORD")?;
    let key = required(settings, "MASH_QDRANT_KEY")?;
    let token = required(settings, TOKEN)?;
    let pair = |name: &str, value: String| (name.to_owned(), value);
    let database = |user: &str, password: &str| {
        format!(
            "postgresql://{user}:{password}@127.0.0.1:{}/mash?sslmode=disable",
            ports.postgres
        )
    };
    let qdrant = layout.qdrant();
    let path = |path: std::path::PathBuf| path.to_string_lossy().into_owned();
    let insights_token = match insights {
        Some(_) => Some(required(settings, INSIGHTS_TOKEN)?),
        None => None,
    };
    let launches = Child::ORDER
        .into_iter()
        .filter(|child| *child != Child::Insights || insights.is_some())
        .map(|child| match child {
            Child::Postgres => Launch {
                child,
                program: programs
                    .join(Program::Postgres.directory())
                    .join("bin/postgres"),
                arguments: super::database::server_arguments(&layout.postgres(), ports.postgres),
                once: Vec::new(),
                environment: Vec::new(),
                without: super::database::POSTGRES_VARIABLES,
                directory: layout.data(),
                port: ports.postgres,
                // A fast shutdown: sessions are ended and everything is
                // written, so the next start needs no recovery.
                stop: Signal::Interrupt,
                grace: super::shutdown::POSTGRES,
            },
            Child::Qdrant => Launch {
                child,
                program: programs.join(Program::Qdrant.directory()).join("qdrant"),
                arguments: Vec::new(),
                once: Vec::new(),
                environment: vec![
                    pair("QDRANT__SERVICE__HOST", "127.0.0.1".to_owned()),
                    pair("QDRANT__SERVICE__HTTP_PORT", ports.qdrant.to_string()),
                    pair("QDRANT__SERVICE__GRPC_PORT", ports.qdrant_grpc.to_string()),
                    pair("QDRANT__SERVICE__API_KEY", key.to_owned()),
                    pair(
                        "QDRANT__STORAGE__STORAGE_PATH",
                        path(qdrant.join("storage")),
                    ),
                    pair(
                        "QDRANT__STORAGE__SNAPSHOTS_PATH",
                        path(qdrant.join("snapshots")),
                    ),
                    pair("QDRANT__TELEMETRY_DISABLED", "true".to_owned()),
                ],
                without: &[],
                directory: qdrant.clone(),
                port: ports.qdrant,
                stop: Signal::Terminate,
                grace: super::shutdown::QDRANT,
            },
            Child::Insights => insights_launch(
                layout,
                insights.unwrap_or(Path::new("")),
                ports.insights.unwrap_or_default(),
                insights_token.unwrap_or_default(),
            ),
            Child::Server => {
                Launch {
                    child,
                    program: server.to_path_buf(),
                    arguments: ["--server-config".into(), layout.server_config().into()]
                        .into_iter()
                        .chain(search.arguments(settings, layout))
                        .chain(gate_arguments.clone())
                        .collect(),
                    once: once.to_vec(),
                    environment: vec![
                        pair("MASH_DATABASE_URL", database("mash", password)),
                        pair(
                            "MASH_ANALYTICS_DATABASE_URL",
                            database("mash_analytics_reader", reader),
                        ),
                        pair(
                            "MASH_QDRANT_URL",
                            format!("http://127.0.0.1:{}", ports.qdrant),
                        ),
                        pair(
                            "MASH_QDRANT_GRPC_URL",
                            format!("http://127.0.0.1:{}", ports.qdrant_grpc),
                        ),
                        pair("MASH_QDRANT_KEY", key.to_owned()),
                        pair(TOKEN, token.to_owned()),
                    ]
                    .into_iter()
                    .chain(search.environment())
                    .chain(ports.insights.zip(insights_token).into_iter().flat_map(
                        |(port, token)| {
                            [
                                pair("MASH_INSIGHTS_URL", format!("http://127.0.0.1:{port}")),
                                pair(INSIGHTS_TOKEN, token.to_owned()),
                            ]
                        },
                    ))
                    .collect(),
                    without: &[],
                    directory: layout.server(),
                    port: ports.server,
                    // What the Compose file stops it with.
                    stop: Signal::Interrupt,
                    grace: super::shutdown::SERVER,
                }
            }
        })
        .collect();
    Ok(Plan {
        layout: layout.clone(),
        version: version.to_owned(),
        ports,
        launches,
    })
}

#[cfg(test)]
mod tests;
