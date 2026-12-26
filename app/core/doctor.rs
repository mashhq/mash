//! One read-only examination that names what is wrong on this machine and
//! the command that repairs it. `status` reports state; this explains it.
//! Nothing here writes, migrates, downloads or starts anything.
use super::inspection;
use super::models::StatusResponse;
use crate::config::{ConnectionState, ResolvedConfig};
use crate::provider::Provider;
use crate::runtime;
use serde::Serialize;
use std::fmt::Write;
use std::path::Path;

mod annotation;
mod connectors;
mod copies;
mod legacy;
mod parity;
mod projects;
use copies::processes;
mod retention;
pub(in crate::core) use retention::claude_cleanup_advice;
use retention::{claude_settings, retention};
#[cfg(test)]
mod tests;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, schemars::JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub enum Check {
    Configuration,
    Index,
    History,
    SearchService,
    Search,
    Models,
    Watcher,
    Processes,
    Copies,
    SharedCopy,
    Integrations,
    Retention,
    /// The Mash Insights runtime of a service without containers here.
    Insights,
    /// Folders seen under repository addresses that are not one project.
    Projects,
    /// The service's background annotation, when it is on.
    Annotation,
    /// Which history features each agent's chats carry (#332).
    ParityMatrix,
    /// History connectors: their control state and last observed scan.
    Connectors,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, schemars::JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum State {
    Ok,
    /// Works, with something worth knowing or doing.
    Warning,
    /// Something Mash is for does not work until this is repaired.
    Problem,
}

#[derive(Debug, Serialize, schemars::JsonSchema)]
pub struct Finding {
    pub(super) check: Check,
    pub(super) state: State,
    pub(super) summary: String,
    /// Why, when the summary alone does not say.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) cause: Option<String>,
    /// A command to run, or an instruction when no single command does it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) repair: Option<String>,
}

impl Finding {
    fn ok(check: Check, summary: impl Into<String>) -> Self {
        Self {
            check,
            state: State::Ok,
            summary: summary.into(),
            cause: None,
            repair: None,
        }
    }

    fn found(check: Check, state: State, summary: impl Into<String>) -> Self {
        Self {
            state,
            ..Self::ok(check, summary)
        }
    }

    fn cause(mut self, cause: impl Into<String>) -> Self {
        self.cause = Some(cause.into());
        self
    }

    fn repair(mut self, repair: impl Into<String>) -> Self {
        self.repair = Some(repair.into());
        self
    }
}

#[derive(Debug, Serialize, schemars::JsonSchema)]
pub struct Response {
    /// No problem was found. Warnings do not make a machine unhealthy.
    healthy: bool,
    problems: usize,
    warnings: usize,
    findings: Vec<Finding>,
}

impl Response {
    fn new(findings: Vec<Finding>) -> Self {
        let count = |state| findings.iter().filter(|f| f.state == state).count();
        let problems = count(State::Problem);
        Self {
            healthy: problems == 0,
            problems,
            warnings: count(State::Warning),
            findings,
        }
    }

    pub fn healthy(&self) -> bool {
        self.healthy
    }

    /// The report as lines a person reads, problems first.
    pub(super) fn text(&self) -> Result<String, serde_json::Error> {
        let mut out = if self.healthy && self.warnings == 0 {
            "Mash doctor: nothing needs attention.\n".to_owned()
        } else {
            format!(
                "Mash doctor: {} problems, {} warnings.\n",
                self.problems, self.warnings
            )
        };
        for state in [State::Problem, State::Warning, State::Ok] {
            for finding in self.findings.iter().filter(|f| f.state == state) {
                let label = serde_json::to_value(finding.state)?;
                let check = serde_json::to_value(finding.check)?;
                let _ = writeln!(
                    out,
                    "[{}] {}: {}",
                    label.as_str().unwrap_or_default(),
                    check.as_str().unwrap_or_default(),
                    finding.summary
                );
                if let Some(cause) = &finding.cause {
                    let _ = writeln!(out, "  Why: {cause}");
                }
                if let Some(repair) = &finding.repair {
                    let _ = writeln!(out, "  Repair: {repair}");
                }
            }
        }
        Ok(out)
    }
}

/// Whether every queued upload was acknowledged.
fn uploads(status: &StatusResponse) -> Option<Finding> {
    if let Some(error) = &status.upload_error {
        return Some(
            Finding::found(
                Check::History,
                State::Problem,
                "Pending uploads cannot be inspected.",
            )
            .cause(error.clone()),
        );
    }
    let queue = status.uploads.as_ref()?;
    Some(if queue.pending_commands == 0 {
        Finding::ok(Check::History, "Every queued upload has been acknowledged.")
    } else {
        Finding::found(
            Check::History,
            State::Warning,
            format!(
                "{} upload commands are waiting for acknowledgement.",
                queue.pending_commands
            ),
        )
        .repair("mash index")
    })
}

pub(super) async fn examine(configuration: &ResolvedConfig, models: &Path) -> Response {
    let mut findings = Vec::new();
    match inspection::status(configuration, None, None).await {
        Ok(status) => {
            let host = crate::core::host().ok();
            let local = host.as_ref().and_then(super::host::local_connection);
            let mut service = connection(
                status.server.as_ref(),
                local.as_ref().map(|local| local.api_url.as_str()),
            );
            // A service started here without containers records which of
            // its programs keeps exiting.
            if service.repair.as_deref() == Some("mash services start")
                && let Some(said) = host.as_ref().and_then(super::host::diagnosis)
            {
                service.cause = Some(said);
            }
            findings.push(service);
            findings.extend(local_service(host.as_ref()).await);
            findings.push(watcher(&status));
            findings.extend(connectors::findings(&status.connectors));
            findings.push(integrations(&status));
            findings.extend(uploads(&status));
            findings.extend(rereads(&status.rereads));
            findings.extend(annotation::findings(&status));
            if status.history.is_some() {
                findings.extend(projects::cases(configuration).await);
            }
            if status.history.is_some() && !status.ready {
                let finding = Finding::found(
                    Check::Search,
                    State::Problem,
                    "The service has not made search current for every machine.",
                );
                findings.push(match status.rereads.first() {
                    // Search waits for history an earlier release read.
                    Some(reread) => finding
                        .cause(
                            "History an earlier release of Mash read has not been read again yet.",
                        )
                        .repair(reread.command.clone()),
                    None => finding.repair("Inspect the Mash service's search readiness and logs."),
                });
            }
        }
        Err(error) => findings.push(
            Finding::found(
                Check::Configuration,
                State::Problem,
                "Mash status could not be inspected.",
            )
            .cause(error.error.message),
        ),
    }
    findings.extend(parity::findings());
    let paths = super::Paths {
        config: Some(configuration.path.clone()),
        models_dir: Some(models.to_path_buf()),
    };
    findings.push(
        crate::blocking(move || Ok(processes(&runtime::inspect(&paths))))
            .await
            .unwrap_or_else(|error| {
                Finding::found(
                    Check::Processes,
                    State::Warning,
                    "Running processes could not be inspected.",
                )
                .cause(error.error.message)
            }),
    );
    findings.extend(copies::copies().await);
    findings.extend(crate::platform::mash_home().and_then(|home| legacy::index(&home)));
    if configuration.providers.contains_key(&Provider::ClaudeCode) {
        findings.extend(
            crate::blocking(|| Ok(retention(claude_settings().as_deref())))
                .await
                .ok()
                .flatten(),
        );
    }
    Response::new(findings)
}

/// A machine's history that an upgrade asks to be read again, with what to
/// run and where.
fn rereads(rereads: &[super::inspection::Reread]) -> impl Iterator<Item = Finding> + '_ {
    rereads.iter().map(|reread| {
        Finding::found(Check::History, State::Warning, reread.summary.clone())
            .cause("This release reads agents' history differently from the release that read these sources.")
            .repair(if reread.here {
                reread.command.clone()
            } else {
                format!("{} on {}", reread.command, reread.node_id)
            })
    })
}

/// What there is to say about a service without containers on this
/// computer beyond whether it answers: its Insights runtime, and whether it
/// stops when its user signs out.
async fn local_service(host: Option<&super::host::Host>) -> Vec<Finding> {
    let mut findings = Vec::new();
    let Some(host) = host else {
        return findings;
    };
    if let Some((note, command)) = super::host::lingering(host).await {
        findings.push(Finding::found(Check::SearchService, State::Warning, note).repair(command));
    }
    findings
}

/// `local` is the address of the service `mash services start` set up on this
/// computer, when it has: that one is repaired by starting it again.
fn connection(server: Option<&crate::config::ServerConnection>, local: Option<&str>) -> Finding {
    let Some(server) = server else {
        return Finding::found(
            Check::Configuration,
            State::Problem,
            "A Mash service connection is required.",
        )
        // `init` starts the service on this computer when none is set up.
        .repair("mash init");
    };
    match server.state {
        ConnectionState::Ready => Finding::ok(
            Check::SearchService,
            format!("Mash service answers at {}.", server.url),
        ),
        ConnectionState::Unavailable | ConnectionState::Unchecked
            if let Some(repair) = server.service.as_ref().and_then(|service| {
                service.repair(&server.url, crate::shared::client::window::VERSION)
            }) =>
        {
            let mut finding = Finding::found(
                Check::SearchService,
                State::Problem,
                format!(
                    "The Mash service at {} does not serve this machine's Mash release.",
                    server.url
                ),
            )
            .repair(repair);
            finding.cause.clone_from(&server.message);
            finding
        }
        ConnectionState::Unavailable | ConnectionState::Unchecked => {
            let mut finding = Finding::found(
                Check::SearchService,
                State::Problem,
                format!("Mash service is unavailable at {}.", server.url),
            )
            .repair(if local == Some(server.url.as_str()) {
                "mash services start"
            } else {
                "Check the service address, credentials and network, then run mash doctor again."
            });
            finding.cause.clone_from(&server.message);
            finding
        }
    }
}

const fn restart_watcher() -> &'static str {
    if cfg!(target_os = "macos") {
        "launchctl kickstart -k gui/$(id -u)/dev.mash.index-watch"
    } else if cfg!(target_os = "linux") {
        "systemctl --user restart mash-index-watch.service"
    } else {
        "Restart the Mash index watcher's scheduled task."
    }
}

fn watcher(status: &StatusResponse) -> Finding {
    match status.watcher.as_ref().map(|watcher| watcher.running) {
        None => Finding::ok(
            Check::Watcher,
            "No watcher service is installed; new chats are indexed when `mash index` runs.",
        ),
        Some(Some(false)) => Finding::found(
            Check::Watcher,
            State::Problem,
            "The watcher service is installed but not running, so new chats are not being indexed.",
        )
        .repair(restart_watcher()),
        Some(Some(true)) => Finding::ok(Check::Watcher, "The watcher service is running."),
        Some(None) => Finding::ok(
            Check::Watcher,
            "A watcher service is installed; whether it is running could not be checked.",
        ),
    }
}

fn integrations(status: &StatusResponse) -> Finding {
    let (attention, next) = status.installation.attention();
    if attention == 0 {
        Finding::ok(Check::Integrations, "Agent integrations need no attention.")
    } else {
        let finding = Finding::found(
            Check::Integrations,
            State::Warning,
            format!("{attention} findings about agent integrations need attention."),
        )
        .repair("mash status --installation");
        // The next step is often that same command; say it once.
        match next.filter(|next| *next != "mash status --installation") {
            Some(next) => finding.cause(next.to_owned()),
            None => finding,
        }
    }
}
