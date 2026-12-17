//! Optional, authenticated service inspection and allowlisted supervisor control.
mod actions;
mod config;
mod manager;
mod model;
mod operations;
mod plugin;
mod probe;
#[cfg(test)]
mod tests;

use axum::extract::{Query, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use serde::Deserialize;
use std::path::{Path, PathBuf};
use std::sync::Arc;

pub(super) struct Services {
    config: Option<config::Configuration>,
    token_hash: Option<blake3::Hash>,
    directory: Option<PathBuf>,
    plugin_runs: plugin::Runs,
    /// Where a plugin reinstall looks for agent CLIs instead of where a
    /// shell would; only tests set it, to stand in for real agents.
    agent_path: Option<std::ffi::OsString>,
}

impl Services {
    pub(super) fn load(path: Option<&Path>) -> Result<Self, crate::AppError> {
        let config = path.map(config::Configuration::load).transpose()?;
        Self::configured(path, config)
    }

    fn configured(
        path: Option<&Path>,
        config: Option<config::Configuration>,
    ) -> Result<Self, crate::AppError> {
        let token_hash = config
            .as_ref()
            .and_then(|c| c.token_env.as_deref())
            .map(|name| config::token(name).map(|s| blake3::hash(s.as_bytes())))
            .transpose()?;
        let directory = path.map(|path| {
            let mut value = path.as_os_str().to_owned();
            value.push(".operations");
            PathBuf::from(value)
        });
        if let Some(directory) = &directory {
            std::fs::create_dir_all(directory).map_err(|_| {
                crate::AppError::configuration("cannot create service operation directory")
            })?;
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                std::fs::set_permissions(directory, std::fs::Permissions::from_mode(0o700))
                    .map_err(|_| {
                        crate::AppError::configuration("cannot protect service operation directory")
                    })?;
            }
        }
        Ok(Self {
            config,
            token_hash,
            directory,
            plugin_runs: plugin::Runs::default(),
            agent_path: None,
        })
    }

    /// Whether local service routes require their configured bearer token.
    pub(super) fn has_token(&self) -> bool {
        self.token_hash.is_some()
    }

    /// Whether this dashboard was started with a services configuration: the
    /// operator's opt-in to managing the machine from it.
    pub(super) fn managed(&self) -> bool {
        self.config.is_some()
    }

    pub(super) fn authorized(&self, headers: &HeaderMap) -> bool {
        let Some(expected) = self.token_hash else {
            return true;
        };
        headers
            .get(axum::http::header::AUTHORIZATION)
            .and_then(|h| h.to_str().ok())
            .and_then(|h| h.strip_prefix("Bearer "))
            .is_some_and(|token| blake3::hash(token.as_bytes()) == expected)
    }

    fn local_id(&self) -> &str {
        self.config.as_ref().map_or("local", |c| c.node.as_str())
    }
}

fn error(status: StatusCode, message: &str) -> Response {
    (status, axum::Json(crate::AppError::configuration(message))).into_response()
}

#[derive(serde::Serialize, schemars::JsonSchema)]
pub(super) struct Access {
    authentication_required: bool,
    local_node: String,
}

#[derive(serde::Serialize, schemars::JsonSchema)]
pub(super) struct Machines {
    machines: Vec<model::Machine>,
}

pub(super) async fn access(State(state): State<Arc<super::Dash>>) -> Response {
    axum::Json(Access {
        authentication_required: state.services.token_hash.is_some(),
        local_node: state.services.local_id().to_owned(),
    })
    .into_response()
}

pub(super) async fn local(State(state): State<Arc<super::Dash>>) -> Response {
    axum::Json(probe::local(state.services.config.as_ref(), &state.paths).await).into_response()
}

pub(super) async fn machines(State(state): State<Arc<super::Dash>>) -> Response {
    let machine = probe::local(state.services.config.as_ref(), &state.paths).await;
    axum::Json(Machines {
        machines: vec![machine],
    })
    .into_response()
}

#[derive(Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub(super) struct Selection {
    machine: String,
    service: String,
}

pub(super) async fn logs(
    State(state): State<Arc<super::Dash>>,
    Query(selection): Query<Selection>,
) -> Response {
    if selection.machine != state.services.local_id() {
        return error(
            StatusCode::NOT_FOUND,
            "This dashboard manages only its own machine",
        );
    }
    let Some(service) = state.services.config.as_ref().and_then(|c| {
        c.services
            .iter()
            .find(|s| format!("managed-{}", s.id) == selection.service)
    }) else {
        return error(
            StatusCode::NOT_FOUND,
            "No configured log source for this service",
        );
    };
    match manager::logs(service).await {
        Ok(text) => axum::Json(Log {
            text,
            checked_at: model::now(),
        })
        .into_response(),
        Err(message) => error(StatusCode::BAD_GATEWAY, &message),
    }
}

#[derive(Deserialize, serde::Serialize, schemars::JsonSchema)]
pub(super) struct Log {
    text: String,
    checked_at: u64,
}

#[derive(Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub(super) struct MachineSelection {
    machine: String,
}

/// This computer's agent setup. Inspection launches nothing: no agent
/// command, MCP server or hook runs.
pub(super) async fn installation(
    State(state): State<Arc<super::Dash>>,
    Query(selection): Query<MachineSelection>,
) -> Response {
    use crate::core::installation::setup;
    if selection.machine != state.services.local_id() {
        return error(
            StatusCode::NOT_FOUND,
            "This dashboard manages only its own machine",
        );
    }
    let paths = state.paths.clone();
    match tokio::task::spawn_blocking(move || setup(&paths)).await {
        Ok(setup) => axum::Json(setup).into_response(),
        Err(_) => error(
            StatusCode::INTERNAL_SERVER_ERROR,
            "Could not inspect agent setup",
        ),
    }
}

/// Adds the service routes, each with what it answers.
pub(super) fn routes(
    router: aide::axum::ApiRouter<Arc<super::Dash>>,
) -> aide::axum::ApiRouter<Arc<super::Dash>> {
    use super::contract::{changes, reads};
    use aide::axum::routing::{get_with, post_with};
    router
        .api_route(
            "/api/services/access",
            get_with(
                access,
                reads::<Access>(
                    "/api/services/access",
                    "Whether service routes need a token, and this machine's ID.",
                ),
            ),
        )
        .api_route(
            "/api/services",
            get_with(
                machines,
                reads::<Machines>("/api/services", "This machine and its services."),
            ),
        )
        .api_route(
            "/api/services/local",
            get_with(
                local,
                reads::<model::Machine>("/api/services/local", "This machine's services."),
            ),
        )
        .api_route(
            "/api/services/log",
            get_with(
                logs,
                reads::<Log>("/api/services/log", "Recent log lines of one service."),
            ),
        )
        .api_route(
            "/api/services/installation",
            get_with(
                installation,
                reads::<crate::core::installation::Setup>(
                    "/api/services/installation",
                    "How each agent on a machine is set up to use Mash.",
                ),
            ),
        )
        .api_route(
            "/api/services/operations",
            get_with(
                actions::history,
                reads::<Vec<operations::Operation>>(
                    "/api/services/operations",
                    "Recent service actions on a machine.",
                ),
            ),
        )
        .api_route(
            "/api/services/action",
            post_with(
                actions::action,
                changes::<operations::Operation>(
                    "/api/services/action",
                    "Start, stop or restart one service, or reinstall a machine's agent plugins.",
                ),
            ),
        )
}

/// A token read from the named environment variable, held to the same rules
/// as service tokens.
pub(super) fn token(name: &str) -> Result<String, crate::AppError> {
    config::token(name)
}
