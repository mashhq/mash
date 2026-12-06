//! `mash uninstall`: remove what Mash created on this machine while running:
//! its user services, its agent connections, and its client state, models and
//! configuration. Without `apply` it reports that plan and changes nothing.
//! The executable stays, for whatever installed it to remove, and so does
//! anything in Mash's directory that these commands did not create.
use std::path::{Path, PathBuf};

use serde::Serialize;

use super::installation::Agent;
use super::models::Paths;
use crate::AppError;
use crate::config::Removal;

mod agents;
mod guidance;
mod removal;
use agents::agents;
use guidance::{binary, next};
mod files;
use files::files;
use removal::{present, remove, size};

/// The watcher service `mash-fleet watch start` installs, per manager.
const WATCHER_UNIT: &str = "mash-index-watch.service";
const WATCHER_LABEL: &str = "dev.mash.index-watch";
const WATCHER_TASK: &str = "mash-index-watch";

#[derive(Debug, Clone, Copy)]
pub struct Request {
    /// Carry the plan out; otherwise only report it.
    pub apply: bool,
}

#[derive(Debug, Serialize, schemars::JsonSchema)]
#[schemars(rename = "Uninstall")]
pub struct Response {
    /// False for a plan: nothing was changed.
    applied: bool,
    services: Vec<Service>,
    agents: Vec<Connection>,
    paths: Vec<Item>,
    /// What this command leaves alone, and why.
    kept: Vec<Kept>,
    binary: Binary,
    next: Vec<String>,
}

impl Response {
    /// A step failed, so something Mash created is still here: exit 1.
    pub(super) fn incomplete(&self) -> bool {
        let failed = |outcome: &Outcome| matches!(outcome, Outcome::Failed { .. });
        self.services.iter().any(|service| failed(&service.outcome))
            || self.paths.iter().any(|item| failed(&item.outcome))
            || self.agents.iter().any(|agent| {
                [&agent.mcp, &agent.plugin]
                    .into_iter()
                    .flatten()
                    .any(|step| failed(&step.outcome))
            })
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, schemars::JsonSchema)]
#[schemars(rename = "UninstallOutcome")]
#[serde(tag = "state", rename_all = "kebab-case")]
enum Outcome {
    /// Would be removed; nothing has changed.
    Planned,
    Removed,
    /// Left to the person: the agent's CLI has no command for this step.
    ByHand,
    Failed {
        message: String,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, schemars::JsonSchema)]
#[schemars(rename = "UninstallServiceKind")]
#[serde(rename_all = "kebab-case")]
enum ServiceKind {
    /// The search service `mash qdrant install` set up.
    Qdrant,
    /// The Mash service `mash start` runs in containers. Its containers are
    /// removed; its history stays in the container runtime's volumes.
    MashService,
    /// The dashboard `mash dash remote` keeps running.
    Dashboard,
    /// The `mash index --watch` job `mash-fleet` installed.
    Watcher,
}

#[derive(Debug, Serialize, schemars::JsonSchema)]
#[schemars(rename = "UninstallService")]
struct Service {
    kind: ServiceKind,
    /// The name its service manager knows it by.
    name: String,
    outcome: Outcome,
}

#[derive(Debug, Serialize, schemars::JsonSchema)]
#[schemars(rename = "UninstallAgent")]
struct Connection {
    agent: Agent,
    #[serde(skip_serializing_if = "Option::is_none")]
    mcp: Option<Step>,
    #[serde(skip_serializing_if = "Option::is_none")]
    plugin: Option<Step>,
}

/// One step that disconnects Mash from an agent: the agent's own `command`,
/// or what to delete `by_hand` where its CLI has none.
#[derive(Debug, Serialize, schemars::JsonSchema)]
#[schemars(rename = "UninstallStep")]
struct Step {
    #[serde(flatten)]
    removal: Removal,
    outcome: Outcome,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, schemars::JsonSchema)]
#[schemars(rename = "UninstallContent")]
#[serde(rename_all = "kebab-case")]
enum Content {
    Configuration,
    /// Pending uploads, checkpoints, runtime records and dashboard preferences.
    ClientState,
    Models,
    /// The program and data owned by the explicit Qdrant installer.
    SearchData,
    /// Node tokens saved by `mash init --join`.
    Tokens,
    /// The dashboard service's token and log.
    Dashboard,
    /// What the agent plugin's hooks remember between sessions.
    HookState,
    /// The plugin folders `mash init` wrote for `OpenCode`, Antigravity and Cursor.
    AgentPlugin,
    /// The local log of every command and tool call.
    UsageLog,
}

#[derive(Debug, Serialize, schemars::JsonSchema)]
#[schemars(rename = "UninstallPath")]
struct Item {
    content: Content,
    path: PathBuf,
    /// Size on disk, with every file that belongs to it.
    bytes: u64,
    outcome: Outcome,
    /// Everything removed with `path`: it and the files beside it that
    /// carry its name.
    #[serde(skip)]
    members: Vec<PathBuf>,
}

#[derive(Debug, Serialize, schemars::JsonSchema)]
#[schemars(rename = "UninstallKept")]
struct Kept {
    #[serde(skip_serializing_if = "Option::is_none")]
    path: Option<PathBuf>,
    reason: String,
}

#[derive(Debug, Serialize, schemars::JsonSchema)]
#[schemars(rename = "UninstallBinary")]
struct Binary {
    #[serde(skip_serializing_if = "Option::is_none")]
    path: Option<PathBuf>,
    /// How to remove the executable once this command has finished.
    remove: String,
}

/// Where this installation keeps its files.
struct Target {
    home: PathBuf,
    config: PathBuf,
    state: PathBuf,
    runtime: PathBuf,
    models: PathBuf,
    /// The user's home directory, which nothing here may delete or contain.
    user: PathBuf,
}

impl Target {
    fn resolve(paths: &Paths) -> Result<Self, AppError> {
        let home = crate::platform::mash_home()
            .ok_or_else(|| AppError::configuration("cannot find the home directory"))?;
        let user = directories::BaseDirs::new()
            .ok_or_else(|| AppError::configuration("cannot find the home directory"))?
            .home_dir()
            .to_path_buf();
        let absolute = |path: &Path| std::path::absolute(path).map_err(AppError::io);
        let config = absolute(&paths.configuration()?)?;
        let state = config
            .parent()
            .ok_or_else(|| AppError::configuration("configuration path has no parent directory"))?
            .to_path_buf();
        Ok(Self {
            config,
            state,
            runtime: crate::runtime::directory(paths)?,
            models: match &paths.models_dir {
                Some(path) => absolute(path)?,
                None => home.join("models"),
            },
            home,
            user,
        })
    }
}

pub(super) async fn run(paths: Paths, request: Request) -> Result<Response, AppError> {
    let target = Target::resolve(&paths)?;
    let config = target.config.clone();
    // A configuration that no longer loads must not block removing it.
    let shared = crate::blocking(move || Ok(crate::config::load(Some(&config)).ok()))
        .await?
        .and_then(|configuration| configuration.shared);
    let custom_paths = paths.config.is_some() || paths.models_dir.is_some();
    let running = crate::blocking(move || Ok(crate::runtime::inspect(&paths).processes.len()))
        .await
        .unwrap_or(0);

    let qdrant = super::qdrant::Host::system().ok();
    let installed = qdrant.as_ref().and_then(super::qdrant::installed);
    let mut services = Vec::new();
    let mut search_data = Vec::new();
    if let Some((service, directories)) = installed {
        search_data = directories;
        let outcome = match (&qdrant, request.apply) {
            (Some(host), true) => outcome(super::qdrant::uninstall(host, true).await),
            _ => Outcome::Planned,
        };
        if let Some(name) = service {
            services.push(Service {
                kind: ServiceKind::Qdrant,
                name,
                outcome,
            });
        }
    }
    if let Ok(host) = super::stack::Host::system()
        && super::stack::installed(&host)
    {
        services.push(Service {
            kind: ServiceKind::MashService,
            name: "mash".to_owned(),
            outcome: if request.apply {
                outcome(super::stack::remove(&host).await)
            } else {
                Outcome::Planned
            },
        });
    }
    if let Some((layout, port)) = crate::remote::installed() {
        services.push(Service {
            kind: ServiceKind::Dashboard,
            name: layout.service().to_owned(),
            outcome: if request.apply {
                outcome(match port {
                    Some(port) => crate::remote::uninstall(&layout, port).await,
                    None => crate::remote::remove_service(&layout).await,
                })
            } else {
                Outcome::Planned
            },
        });
    }
    services.extend(watcher(request.apply).await);

    let agents = agents(request.apply).await;

    let (paths, mut kept) =
        crate::blocking(move || Ok(files(&target, &search_data, request))).await?;
    kept.push(Kept {
        path: None,
        reason: "Your agents' own chat histories: Mash only ever read them.".to_owned(),
    });
    kept.push(Kept {
        path: None,
        reason: "The Mash service's history: its PostgreSQL and Qdrant data are volumes of your container runtime, and its credentials are in ~/.mash/service. `docker compose down --volumes` run in that directory deletes the history for good.".to_owned(),
    });
    if let Some(shared) = shared {
        kept.push(Kept {
            path: None,
            reason: format!(
                "History uploaded to {} by machine `{}` is retained by the service.",
                shared.api_url, shared.node_id
            ),
        });
    }

    let binary = binary(std::env::current_exe().ok().as_deref());
    let mut response = Response {
        applied: request.apply,
        services,
        agents,
        paths,
        kept,
        binary,
        next: Vec::new(),
    };
    response.next = next(&response, request, custom_paths, running);
    Ok(response)
}

fn outcome<T>(result: Result<T, AppError>) -> Outcome {
    match result {
        Ok(_) => Outcome::Removed,
        Err(error) => Outcome::Failed {
            message: error.error.message,
        },
    }
}

/// The watcher job `mash-fleet watch start` installs, where this machine's
/// service manager has one.
async fn watcher(apply: bool) -> Option<Service> {
    use crate::service::{ServiceState, Supervisor, UserService};
    let service = if cfg!(windows) {
        UserService {
            supervisor: Supervisor::ScheduledTask,
            name: WATCHER_TASK.to_owned(),
            // The task is registered without a definition file here.
            definition: PathBuf::new(),
            windows_cleanup: None,
        }
    } else {
        // A unit file or property list on disk says it is installed.
        let definition = crate::watch::installed_definition()?;
        UserService {
            supervisor: if cfg!(target_os = "macos") {
                Supervisor::LaunchAgent
            } else {
                Supervisor::SystemdUser
            },
            name: if cfg!(target_os = "macos") {
                WATCHER_LABEL
            } else {
                WATCHER_UNIT
            }
            .to_owned(),
            definition,
            windows_cleanup: None,
        }
    };
    if service.supervisor == Supervisor::ScheduledTask {
        // A scheduled task has no file to look for, so ask the scheduler.
        let state = crate::service::state(&service).await.ok()?;
        if matches!(state, ServiceState::NotInstalled | ServiceState::Unknown) {
            return None;
        }
    }
    Some(Service {
        kind: ServiceKind::Watcher,
        name: service.name.clone(),
        outcome: if apply {
            match crate::service::remove(&service).await {
                Ok(()) => Outcome::Removed,
                Err(failure) => Outcome::Failed {
                    message: failure.describe(),
                },
            }
        } else {
            Outcome::Planned
        },
    })
}

#[cfg(test)]
mod tests;
