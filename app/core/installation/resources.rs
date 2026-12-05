//! Read-only native source and service connection evidence.
use super::{Component, Finding, State};
use crate::{core::Paths, provider::Provider};
use serde::Serialize;
use std::path::{Path, PathBuf};

#[derive(Debug, Serialize)]
pub(super) struct Report {
    pub(super) findings: Vec<Finding>,
    providers: Vec<ProviderStatus>,
    configuration_loaded: bool,
    runtimes: crate::runtime::Inventory,
}

#[derive(Debug, Serialize)]
struct ProviderStatus {
    provider: Provider,
    configured: bool,
    roots: Vec<Root>,
    next_action: &'static str,
}

#[derive(Debug, Serialize)]
struct Root {
    path: PathBuf,
    state: State,
}

impl Report {
    pub(super) fn service(&mut self, result: Result<crate::shared::Freshness, crate::AppError>) {
        let (state, message, remediation) = match result {
            Ok(history)
                if !history.nodes.is_empty()
                    && history.nodes.iter().all(|node| node.lexical_current) =>
            {
                (
                    State::Present,
                    "Mash service is reachable and search is current.".into(),
                    None,
                )
            }
            Ok(_) => (
                State::Unverified,
                "Mash service is reachable; search is catching up with history.".into(),
                Some("Inspect service readiness with `mash status`.".into()),
            ),
            Err(error) => (
                State::Failed,
                error.error.message,
                Some(
                    "Check the configured Mash service address, credentials and running service."
                        .into(),
                ),
            ),
        };
        self.findings.push(Finding {
            component: Component::Server,
            state,
            path: None,
            message,
            remediation,
        });
    }
}

pub(super) fn inspect(paths: &Paths) -> Report {
    let mut report = Report {
        findings: vec![],
        providers: vec![],
        configuration_loaded: false,
        runtimes: crate::runtime::inspect(paths),
    };
    add_runtime_findings(&mut report);
    inspect_configuration(&mut report, paths);
    report
}

fn add_runtime_findings(report: &mut Report) {
    for process in &report.runtimes.processes {
        let state = match process.state {
            crate::runtime::State::Current => continue,
            crate::runtime::State::Superseded | crate::runtime::State::DifferentBuild => {
                State::Outdated
            }
            crate::runtime::State::Unverified => State::Unverified,
        };
        report.findings.push(Finding {
            component: Component::Runtime,
            state,
            path: None,
            message: format!("Live Mash process {} has a replaced/unverified executable or a different build from this observer. Inspect resources.runtimes for the precise state.", process.pid),
            remediation: Some("Reconnect that MCP session or restart its explicit `mash index --watch`. Replacement of its invocation path blocks new writes; an unchanged old release path does not. Already admitted work may finish.".into()),
        });
    }
    if !report.runtimes.complete {
        report.findings.push(Finding {
            component: Component::Runtime,
            state: State::Unverified,
            path: None,
            message: "Runtime records could not be completely inspected.".into(),
            remediation: Some("Check runtime-directory access. Older releases without runtime registration remain outside this inventory.".into()),
        });
    }
}

fn inspect_configuration(report: &mut Report, paths: &Paths) {
    match crate::config::load(paths.config.as_deref()) {
        Ok(config) => {
            report.configuration_loaded = config.loaded;
            // Before setup, list the history locations `mash init` would
            // configure rather than the built-in defaults.
            let detected = (!config.loaded)
                .then(|| crate::config::init::detect().unwrap_or_default());
            let providers = detected.as_ref().unwrap_or(&config.providers);
            for &provider in Provider::ALL {
                let roots = providers.get(&provider);
                if provider == Provider::Codex {
                    for path in unconfigured_codex_stores(roots.map_or(&[], Vec::as_slice)) {
                        report.findings.push(Finding {
                            component: Component::Configuration,
                            state: State::Missing,
                            path: Some(path),
                            message: "A Codex paginated history database exists beside a configured sessions directory but is outside the configured roots. A completed JSONL scan does not cover this history.".into(),
                            remediation: Some("Add this thread_history_1.sqlite path to providers.codex.roots; its sibling state_5.sqlite is required metadata. Then run an explicit all-history refresh.".into()),
                        });
                    }
                }
                if config.loaded && roots.is_some_and(|roots| roots.iter().any(|path| root_state(path).needs_attention())) {
                    report.findings.push(Finding {
                        component: Component::Configuration,
                        state: State::Invalid,
                        path: Some(config.path.clone()),
                        message: format!("A configured {} history root is missing or is not a file/directory; inspect this provider's root states.", provider.as_str()),
                        remediation: Some("Correct the configured roots or remove the provider configuration if it is not used on this machine.".into()),
                    });
                }
                report.providers.push(ProviderStatus {
                    provider,
                    // Built-in default roots are not a configuration.
                    configured: config.loaded && roots.is_some_and(|roots| !roots.is_empty()),
                    roots: roots.into_iter().flatten().map(|path| Root { path: path.clone(), state: root_state(path) }).collect(),
                    next_action: "Review configured roots and access first; run `mash index` after setup. Recorded scan completion does not certify current source freshness. Use `mash status --coverage` for retained-history details.",
                });
            }
        }
        Err(_) => report.findings.push(Finding {
            component: Component::Configuration,
            state: State::Invalid,
            path: paths.config.clone(),
            message: "Mash configuration cannot be loaded; provider setup is unverified. Agent and index diagnostics remain available.".into(),
            remediation: Some("Correct the node TOML configuration; ordinary `mash status` provides its validation error.".into()),
        }),
    }
}

pub(super) fn setup_needs_attention(paths: &Paths) -> bool {
    let runtimes = crate::runtime::inspect(paths);
    if !runtimes.complete
        || runtimes
            .processes
            .iter()
            .any(|process| process.state != crate::runtime::State::Current)
    {
        return true;
    }
    match crate::config::load(paths.config.as_deref()) {
        Ok(config) => {
            !unconfigured_codex_stores(
                config
                    .providers
                    .get(&Provider::Codex)
                    .map_or(&[], Vec::as_slice),
            )
            .is_empty()
                || config.loaded
                    && config
                        .providers
                        .values()
                        .flatten()
                        .any(|path| root_state(path).needs_attention())
        }
        Err(_) => true,
    }
}

fn unconfigured_codex_stores(roots: &[PathBuf]) -> Vec<PathBuf> {
    roots
        .iter()
        .filter(|root| {
            root.file_name()
                .is_some_and(|name| name == "sessions" || name == "archived_sessions")
        })
        .filter_map(|root| {
            root.parent()
                .map(|parent| parent.join("thread_history_1.sqlite"))
        })
        .filter(|database| {
            database.is_file() && !roots.iter().any(|root| database.starts_with(root))
        })
        .collect::<std::collections::BTreeSet<_>>()
        .into_iter()
        .collect()
}

fn root_state(path: &Path) -> State {
    match std::fs::metadata(path) {
        Ok(metadata) if metadata.is_dir() => {
            if std::fs::read_dir(path).is_ok() {
                State::Present
            } else {
                State::Unverified
            }
        }
        Ok(metadata) if metadata.is_file() => {
            if std::fs::File::open(path).is_ok() {
                State::Present
            } else {
                State::Unverified
            }
        }
        Ok(_) => State::Invalid,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => State::Missing,
        Err(_) => State::Unverified,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn installation_and_help_notice_report_a_superseded_live_runtime() {
        let directory = tempfile::tempdir().unwrap();
        let executable = directory.path().join("mash");
        std::fs::write(&executable, "running").unwrap();
        let config = directory.path().join("config.toml");
        std::fs::write(&config, "version=1\nproviders={}\n").unwrap();
        let paths = Paths {
            config: Some(config),
            db: Some(directory.path().join("index.sqlite3")),
            ..Paths::default()
        };
        let lease = crate::runtime::Lease::fixture(&paths, &executable);
        assert!(!setup_needs_attention(&paths));
        std::fs::write(&executable, "new executable").unwrap();
        let report = inspect(&paths);
        assert!(
            report
                .findings
                .iter()
                .any(|finding| matches!(finding.component, Component::Runtime)
                    && finding.state == State::Outdated)
        );
        assert!(setup_needs_attention(&paths));
        drop(lease);
        assert!(!setup_needs_attention(&paths));
    }

    #[test]
    fn installation_detects_codex_history_outside_configured_jsonl_roots() {
        let directory = tempfile::tempdir().unwrap();
        let sessions = directory.path().join("sessions");
        let store = directory.path().join("thread_history_1.sqlite");
        std::fs::create_dir(&sessions).unwrap();
        assert_eq!(
            unconfigured_codex_stores(std::slice::from_ref(&sessions)),
            Vec::<PathBuf>::new()
        );
        std::fs::write(&store, []).unwrap();
        assert_eq!(
            unconfigured_codex_stores(std::slice::from_ref(&sessions)),
            std::slice::from_ref(&store)
        );
        assert_eq!(
            unconfigured_codex_stores(&[sessions, store]),
            Vec::<PathBuf>::new()
        );
        assert_eq!(
            unconfigured_codex_stores(&[directory.path().into()]),
            Vec::<PathBuf>::new()
        );
    }
}
