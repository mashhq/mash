//! What each program of a service without containers is given: the same
//! settings the Compose file passes its containers, with loopback addresses
//! in place of container names. Credentials go through the environment.
use super::super::files::{NATIVE_PORTS, setting};
use super::super::{GROUP, NODE, TOKEN};
use super::layout::Layout;
use super::owner::{Launch, Plan};
use super::release::Program;
use super::state::{Child, Ports};
use crate::AppError;
use crate::platform::daemon::Signal;
use std::path::Path;
use std::time::Duration;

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

/// The ports the settings name.
pub(super) fn ports(settings: &str) -> Result<Ports, AppError> {
    let [postgres, qdrant, qdrant_grpc] = NATIVE_PORTS;
    Ok(Ports {
        server: port(settings, "MASH_PORT")?,
        postgres: port(settings, postgres)?,
        qdrant: port(settings, qdrant)?,
        qdrant_grpc: port(settings, qdrant_grpc)?,
    })
}

/// The server's configuration: `deployment/compose/server.toml` with the
/// service's own address and data directory, and no Insights runtime.
pub(super) fn server_config(layout: &Layout, settings: &str) -> Result<String, AppError> {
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
    Ok(format!(
        "# Written by the Mash service each time it starts.\n\
         version = 1\n\
         listen = \"{listen}\"\n\
         database_url_env = \"MASH_DATABASE_URL\"\n\
         analytics_database_url_env = \"MASH_ANALYTICS_DATABASE_URL\"\n\
         data_dir = {}\n\
         qdrant_url_env = \"MASH_QDRANT_URL\"\n\
         qdrant_grpc_url_env = \"MASH_QDRANT_GRPC_URL\"\n\
         qdrant_api_key_env = \"MASH_QDRANT_KEY\"\n\n\
         [[nodes]]\n\
         group_id = \"{GROUP}\"\n\
         node_id = \"{NODE}\"\n\
         token_env = \"{TOKEN}\"\n\n\
         [views.build]\n\
         representations = \"lexical-only\"\n",
        toml::Value::String(data.to_owned()),
    ))
}

/// How the owner starts and stops each program, in starting order.
pub(super) fn plan(
    layout: &Layout,
    settings: &str,
    server: &Path,
    version: &str,
) -> Result<Plan, AppError> {
    let ports = ports(settings)?;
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
    let launches = Child::ORDER
        .into_iter()
        .map(|child| match child {
            Child::Postgres => Launch {
                child,
                program: programs
                    .join(Program::Postgres.directory())
                    .join("bin/postgres"),
                arguments: super::database::server_arguments(&layout.postgres(), ports.postgres),
                environment: Vec::new(),
                postgres: true,
                directory: layout.data(),
                port: ports.postgres,
                // A fast shutdown: sessions are ended and everything is
                // written, so the next start needs no recovery.
                stop: Signal::Interrupt,
                grace: Duration::from_mins(1),
            },
            Child::Qdrant => Launch {
                child,
                program: programs.join(Program::Qdrant.directory()).join("qdrant"),
                arguments: Vec::new(),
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
                postgres: false,
                directory: qdrant.clone(),
                port: ports.qdrant,
                stop: Signal::Terminate,
                grace: Duration::from_secs(30),
            },
            Child::Server => Launch {
                child,
                program: server.to_path_buf(),
                arguments: vec!["--server-config".into(), layout.server_config().into()],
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
                ],
                postgres: false,
                directory: layout.server(),
                port: ports.server,
                // What the Compose file stops it with.
                stop: Signal::Interrupt,
                grace: Duration::from_secs(30),
            },
        })
        .collect();
    Ok(Plan {
        layout: layout.clone(),
        version: version.to_owned(),
        ports,
        launches,
    })
}
