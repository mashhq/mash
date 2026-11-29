//! `mash init`: write a configuration for the histories on this machine,
//! register Mash with installed agents through their own CLIs, then index.
use std::ffi::OsString;
use std::path::{Path, PathBuf};

use serde::Serialize;

use super::installation::Agent;
use super::models::{IndexMode, IndexRequest, Operation, Paths, Response};
use crate::AppError;
mod agents;
pub(super) mod bundle;
mod guidance;
mod marketplace;
mod opencode;
use guidance::{BROWSE_NOW, CONNECT_NOW, agent_next_steps, index_later};
pub(super) mod backfill;
mod join;
mod terminal;
pub(super) use agents::run;
pub use agents::{on_path, which};
pub use join::join_plan;
pub(super) use join::preflight_with_join;

/// The plugin marketplace that `init` adds to agents unless told otherwise.
pub const MARKETPLACE: &str = "mashhq/mash";

#[derive(Debug, Clone)]
pub struct InitRequest {
    /// Replace an existing configuration (kept as `config.toml.previous`).
    pub force: bool,
    pub agents: bool,
    pub index: bool,
    pub marketplace: String,
    /// Explicit wizard selections; absent for unattended setup.
    pub plan: Option<InitPlan>,
    /// A join string to redeem once the checks pass. Its plan is in `plan`;
    /// the token it yields is saved only after the server accepts it.
    pub join: Option<crate::shared::join::Join>,
    pub selected_agents: Option<Vec<super::installation::Agent>>,
    pub backfill_memory: Option<super::installation::Agent>,
    /// Look for agent CLIs only on this PATH, not where a shell would (tests).
    pub agent_path: Option<OsString>,
}

#[derive(Debug, Clone)]
pub struct InitPlan {
    pub choices: crate::config::init::Choices,
    /// Compare before writing so a config edited while prompting is not replaced.
    pub previous: Option<String>,
}

#[derive(Debug, Serialize)]
pub struct InitResponse {
    config: ConfigOutcome,
    agents: Vec<AgentOutcome>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(in crate::core) index: Option<Box<Response>>,
    /// Why the first index failed. The configuration and agent steps above
    /// were kept; the same error goes to stderr and sets the exit status.
    #[serde(skip_serializing_if = "Option::is_none", serialize_with = "error_body")]
    pub(in crate::core) index_error: Option<AppError>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(in crate::core) memory: Option<backfill::Outcome>,
    next: Vec<String>,
    /// How to keep Claude Code from deleting its chats, also in `next`; the
    /// terminal summary shows it on its own.
    #[serde(skip)]
    retention: Option<String>,
}

#[expect(clippy::ref_option, reason = "serde's serialize_with signature")]
fn error_body<S: serde::Serializer>(
    error: &Option<AppError>,
    serializer: S,
) -> Result<S::Ok, S::Error> {
    error
        .as_ref()
        .map(|error| &error.error)
        .serialize(serializer)
}

/// What setup changed, without the first index: for a caller that shows the
/// outcome and starts indexing separately.
#[derive(Debug, Serialize, schemars::JsonSchema)]
#[schemars(rename = "InitReport")]
pub struct InitReport {
    config: ConfigOutcome,
    agents: Vec<AgentOutcome>,
    next: Vec<String>,
}

impl InitResponse {
    /// The dashboard presents index status and next steps separately, so omit
    /// the trailing terminal advice to run `mash index`.
    pub fn into_report(mut self) -> InitReport {
        if self.index.is_none() {
            self.next.pop();
        }
        InitReport {
            config: self.config,
            agents: self.agents,
            next: self.next,
        }
    }

    /// An agent's registration names a missing or different executable and
    /// could not be replaced, so `init` exits 1.
    pub(in crate::core) fn left_stale_registration(&self) -> bool {
        self.agents
            .iter()
            .any(|agent| matches!(agent.mcp, Step::Stale { .. }))
    }

    /// Keep the setup report when the first index fails, and say what is
    /// left: setup is saved, so `mash index` finishes it.
    pub(in crate::core) fn index_failed(&mut self, error: AppError) {
        let step = if error.error.kind == crate::ErrorKind::QdrantUnavailable {
            "Setup was saved, but the first index stopped because Qdrant did not answer (see index_error for how to start it). Start Qdrant, then run `mash index` to finish."
        } else {
            "Setup was saved, but the first index failed (see index_error). Fix that, then run `mash index` to finish."
        };
        self.next.insert(0, step.to_owned());
        self.index_error = Some(error);
    }
}

/// Indexing needs Qdrant, so check it before `init` changes anything: a
/// refused check leaves configuration and agent settings as they were.
pub(super) async fn preflight(paths: &Paths, request: &InitRequest) -> Result<(), AppError> {
    if !request.index {
        return Ok(());
    }
    let config_path = match &paths.config {
        Some(path) => path.clone(),
        None => crate::config::default_path()?,
    };
    // A kept or reviewed configuration keeps its Qdrant settings; a newly
    // written one uses the defaults.
    let kept = config_path.exists()
        && request
            .plan
            .as_ref()
            .map_or(!request.force, |plan| plan.previous.is_some());
    let qdrant = if kept {
        crate::blocking(move || crate::config::load(Some(&config_path)))
            .await?
            .qdrant
    } else {
        crate::config::QdrantConfig::default()
    };
    crate::views::qdrant::check(&qdrant).await.map_err(|mut error| {
        let rerun = "rerun `mash init`";
        let unavailable = (error.error.kind == crate::ErrorKind::QdrantUnavailable)
            .then(|| {
                crate::views::qdrant::unavailable_message(&qdrant.url, Some(BROWSE_NOW), rerun)
            })
            .flatten();
        error.error.message = match unavailable {
            Some(message) => {
                error.error.recommended_action = Some(crate::Action::StartQdrant);
                format!("`mash init` changed nothing. {CONNECT_NOW} {message}")
            }
            None => format!(
                "`mash init` changed nothing: indexing needs the local Qdrant service. {} Then {rerun}.",
                error.error.message
            ),
        };
        error
    })
}

#[derive(Debug, Serialize, schemars::JsonSchema)]
#[schemars(rename = "InitConfiguration")]
pub struct ConfigOutcome {
    path: PathBuf,
    /// False when an existing configuration was kept.
    written: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    providers: Option<crate::provider::ProviderRoots>,
    #[serde(skip_serializing_if = "Option::is_none")]
    search: Option<&'static str>,
    /// Where `--force` kept the configuration it replaced.
    #[serde(skip_serializing_if = "Option::is_none")]
    previous: Option<PathBuf>,
    /// Agents newly recorded under `[agents] connected`, which
    /// `mash status --installation` then expects to stay connected.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    recorded_agents: Vec<Agent>,
}

#[derive(Debug, Serialize, schemars::JsonSchema)]
#[schemars(rename = "InitAgent")]
pub struct AgentOutcome {
    agent: Agent,
    mcp: Step,
    plugin: Step,
    /// The settings files and plugin directories the agent's own CLI edits,
    /// and the plugin folder Mash writes for an agent without a marketplace.
    files: Vec<PathBuf>,
    /// What removes the MCP registration and the plugin `init` added: the
    /// agent CLI's commands, or what to delete by hand where it has none.
    undo: [&'static str; 2],
}

#[derive(Debug, Serialize, schemars::JsonSchema)]
#[schemars(rename = "InitStep")]
#[serde(tag = "state", rename_all = "kebab-case")]
pub enum Step {
    Done {
        command: String,
    },
    AlreadyPresent,
    /// The registration named `stale`, a missing or different executable,
    /// and was removed and added again with this binary.
    Replaced {
        stale: String,
        command: String,
    },
    /// The registration names `stale` and could not be replaced; `command`
    /// replaces it.
    Stale {
        stale: String,
        command: String,
        message: String,
    },
    Failed {
        command: String,
        message: String,
    },
}

pub(super) async fn init(paths: Paths, request: InitRequest) -> Result<InitResponse, AppError> {
    let config_path = match &paths.config {
        Some(path) => path.clone(),
        None => crate::config::default_path()?,
    };
    let models = paths
        .models_dir
        .clone()
        .unwrap_or_else(super::default_models_path);
    let mut next = Vec::new();
    let mut config = if config_path.exists() && !request.force && request.plan.is_none() {
        ConfigOutcome {
            path: config_path,
            written: false,
            providers: None,
            search: None,
            previous: None,
            recorded_agents: Vec::new(),
        }
    } else {
        let semantic = crate::semantic::Models::new(models).is_installed();
        let editing = request
            .plan
            .as_ref()
            .is_some_and(|plan| plan.previous.is_some());
        let path = config_path.clone();
        let (providers, previous) =
            crate::blocking(move || write_configuration(&path, semantic, request.plan.as_ref()))
                .await?;
        next.extend(terminal::search_guidance(editing, semantic).map(str::to_owned));
        ConfigOutcome {
            path: config_path,
            written: true,
            providers: Some(providers),
            search: (!editing).then_some(if semantic {
                "semantic"
            } else {
                "exact-mention"
            }),
            previous,
            recorded_agents: Vec::new(),
        }
    };
    let agents = if request.agents {
        let exe = std::env::current_exe().map_err(AppError::io)?;
        let mut command = vec![exe.into_os_string()];
        for (flag, value) in [
            ("--config", &paths.config),
            ("--db", &paths.db),
            ("--models-dir", &paths.models_dir),
        ] {
            if let Some(value) = value {
                command.push(flag.into());
                command.push(std::path::absolute(value).map_err(AppError::io)?.into());
            }
        }
        command.push("mcp".into());
        let selected = request.selected_agents.as_deref();
        register(
            &command,
            &request.marketplace,
            selected,
            request.agent_path.as_deref(),
        )
        .await
    } else {
        Vec::new()
    };
    if agents.is_empty() && request.agents {
        next.push("No Claude Code, Codex, GitHub Copilot or OpenCode CLI was found on this machine. CLI search and the dashboard still work; to connect an agent, see https://getmash.io/agents/".to_owned());
    }
    record_agents(&mut config, &agents, &mut next).await;
    let retention = crate::blocking(|| Ok(super::doctor::claude_cleanup_advice()))
        .await
        .unwrap_or_default();
    next.extend(retention.clone());
    if !request.index {
        // Indexing reports an unreadable configuration itself.
        let path = config.path.clone();
        let observed = match crate::blocking(move || crate::config::load(Some(&path))).await {
            Ok(loaded) => Some(crate::views::qdrant::reachability(&loaded.qdrant).await),
            Err(_) => None,
        };
        next.push(index_later(observed));
    }
    Ok(InitResponse {
        config,
        agents,
        index: None,
        index_error: None,
        memory: None,
        next,
        retention,
    })
}

/// Record the agents whose MCP registration is in place, then add each
/// agent's next steps and how to undo setup.
async fn record_agents(
    config: &mut ConfigOutcome,
    agents: &[AgentOutcome],
    next: &mut Vec<String>,
) {
    let connected: Vec<Agent> = agents
        .iter()
        .filter(|agent| {
            matches!(
                agent.mcp,
                Step::Done { .. } | Step::AlreadyPresent | Step::Replaced { .. }
            )
        })
        .map(|agent| agent.agent)
        .collect();
    if !connected.is_empty() {
        let path = config.path.clone();
        let recorded = connected.clone();
        match crate::blocking(move || {
            crate::config::init::record_connected_agents(&path, &recorded)
        })
        .await
        {
            Ok(true) => config.recorded_agents = connected,
            Ok(false) => {}
            Err(error) => next.push(format!(
                "Could not record the connected agents in {}, so `mash status --installation` will not report them as broken if their registration disappears: {}",
                config.path.display(),
                error.error.message
            )),
        }
    }
    next.extend(agent_next_steps(agents));
    if !agents.is_empty() {
        next.push(format!("To undo agent setup, {}. To remove everything Mash set up here, run `mash uninstall`: it lists what it would remove and changes nothing without --yes.", guidance::undo(agents)));
    }
}

fn write_configuration(
    path: &Path,
    semantic: bool,
    plan: Option<&InitPlan>,
) -> Result<(crate::provider::ProviderRoots, Option<PathBuf>), AppError> {
    let providers = match plan {
        Some(plan) => plan.choices.providers.clone(),
        None => crate::config::init::detect()?,
    };
    if providers.is_empty() {
        return Err(AppError::configuration(
            "no supported agent history was found in its default location. Save a chat with a supported agent, then run `mash init` again. If your chats are stored elsewhere, choose their folder in interactive setup. See https://getmash.io/troubleshooting/#nothing-is-indexed-yet",
        ));
    }
    let text = if let Some(plan) = plan {
        let current = match std::fs::read_to_string(path) {
            Ok(text) => Some(text),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => None,
            Err(error) => return Err(AppError::io(error)),
        };
        if current != plan.previous {
            return Err(AppError::configuration(
                "configuration changed during setup; run `mash init` again",
            ));
        }
        let base = match &plan.previous {
            Some(text) => text.clone(),
            None => crate::config::init::render(&providers, semantic)?,
        };
        crate::config::init::configure(&base, &plan.choices)?
    } else {
        crate::config::init::render(&providers, semantic)?
    };
    let previous = crate::config::init::write(path, &text)?;
    Ok((providers, previous))
}

/// The first index: `mash index` with the configured defaults.
pub(super) fn first_index() -> Operation {
    Operation::Index(IndexRequest {
        mode: IndexMode::from_rebuild_flag(false),
        full: false,
        provider: Vec::new(),
        since_days: None,
        all_history: false,
        reading: crate::core::Reading::Changed,
        defer_publication: false,
        backfill: None,
    })
}

/// Register the MCP server and plugin with each agent CLI found here. A
/// failure is reported per step; it never stops the others.
async fn register(
    command: &[OsString],
    marketplace: &str,
    selected: Option<&[Agent]>,
    only: Option<&std::ffi::OsStr>,
) -> Vec<AgentOutcome> {
    let mut outcomes = Vec::new();
    for kind in Agent::ALL {
        if selected.is_some_and(|agents| !agents.contains(&kind)) {
            continue;
        }
        let Some(program) = agents::find(kind.program(), only).await else {
            continue;
        };
        // Each agent is connected the way its own CLI allows.
        let (mcp, plugin) = match kind {
            Agent::ClaudeCode | Agent::Codex | Agent::Copilot => {
                marketplace::connect(&program, kind, command, marketplace).await
            }
            Agent::Opencode => opencode::connect(&program, command).await,
        };
        let files = crate::blocking(move || Ok(super::installation::edited_files(kind)))
            .await
            .unwrap_or_default();
        outcomes.push(AgentOutcome {
            agent: kind,
            mcp,
            plugin,
            files,
            undo: [kind.remove_mcp().text(), kind.remove_plugin().text()],
        });
    }
    outcomes
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::provider::{Provider, ProviderRoots};

    #[test]
    fn setup_wizard_refuses_changed_config_and_preserves_backup() {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("config.toml");
        let providers = ProviderRoots::from([(Provider::Codex, vec![root.path().to_owned()])]);
        let original = crate::config::init::render(&providers, false).unwrap();
        std::fs::write(&path, &original).unwrap();
        let plan = InitPlan {
            choices: crate::config::init::Choices {
                records: crate::records::capture::Policy::default(),
                providers,
                since_days: Some(14),
                shared: None,
                hold_publication: false,
            },
            previous: Some(original.clone()),
        };
        std::fs::write(&path, "# concurrent edit\n").unwrap();
        assert!(write_configuration(&path, false, Some(&plan)).is_err());
        assert_eq!(
            std::fs::read_to_string(&path).unwrap(),
            "# concurrent edit\n"
        );
        assert!(!root.path().join("config.toml.previous").exists());
        std::fs::write(&path, &original).unwrap();
        write_configuration(&path, false, Some(&plan)).unwrap();
        assert_eq!(
            std::fs::read_to_string(root.path().join("config.toml.previous")).unwrap(),
            original
        );
        assert_eq!(
            crate::config::load(Some(&path)).unwrap().since_days,
            Some(14)
        );
    }
}
