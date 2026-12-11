//! The agents' connections and the long-lived processes: whether each
//! starts this Mash, and by a path the next upgrade keeps current.
use super::super::{Check, Finding, State, restart_watcher};
use crate::core::installation::{Agent, Registration, registration};
use crate::runtime;
use std::path::{Path, PathBuf};

/// How this Mash should be named in a repair that runs it again.
pub(super) struct Rerun {
    /// This executable, resolved.
    pub this: PathBuf,
    /// The link its installation keeps current, when this is a build in a
    /// folder of its own.
    pub launcher: Option<PathBuf>,
    /// Whether this is a build in a folder of its own.
    pub versioned: bool,
}

impl Rerun {
    pub(super) fn here(this: &Path) -> Self {
        Self {
            this: this.to_path_buf(),
            launcher: runtime::stable_launcher(),
            versioned: crate::platform::launcher::versioned(
                this,
                env!("CARGO_PKG_VERSION"),
                crate::build_revision(),
            ),
        }
    }

    /// The command that runs `mash ARGUMENTS` from a path that stays
    /// current: the link when there is one, this executable when it is not a
    /// build in a folder of its own. A build's own folder is never named,
    /// since the next upgrade leaves what it registers behind.
    pub(super) fn command(&self, arguments: &str) -> String {
        match &self.launcher {
            Some(launcher) => format!("{} {arguments}", launcher.display()),
            None if self.versioned => format!(
                "Run `mash {arguments}` with the `mash` command your installation keeps current, not {}, which the next upgrade leaves behind.",
                self.this.display()
            ),
            None => format!("{} {arguments}", self.this.display()),
        }
    }
}

/// Agents whose Mash connection starts some other program, or this build by
/// its own folder.
pub(super) async fn connections(rerun: &Rerun) -> Vec<Finding> {
    let mut findings = Vec::new();
    for agent in Agent::ALL {
        let found = crate::blocking(move || Ok(registration(agent))).await;
        if let Ok(found) = found
            && let Some(finding) = connection(agent, found, rerun)
        {
            findings.push(finding);
        }
    }
    findings
}

fn connection(agent: Agent, found: Registration, rerun: &Rerun) -> Option<Finding> {
    let name = agent.display_name();
    let finding = match found {
        Registration::Stale { command } => Finding::found(
            Check::Copies,
            State::Warning,
            format!("{name}'s Mash connection runs `{command}`, not this copy."),
        ),
        Registration::Pinned { command } => Finding::found(
            Check::Copies,
            State::Warning,
            format!(
                "{name}'s Mash connection runs `{command}`, this build's own file, not {}.",
                rerun
                    .launcher
                    .as_deref()
                    .map_or_else(|| "the `mash` command".to_owned(), |path| path.display().to_string()),
            ),
        )
        .cause("The next upgrade puts the new build in another folder and leaves the connection on this one, where its writes fail."),
        Registration::Current | Registration::Unknown => return None,
    };
    Some(finding.repair(rerun.command("init --yes --no-index")))
}

/// Long-lived Mash processes left running on a build that has been replaced.
pub(in crate::core::doctor) fn processes(inventory: &runtime::Inventory) -> Finding {
    let stale = |kind: fn(&runtime::Kind) -> bool| {
        inventory
            .processes
            .iter()
            .filter(|process| process.state != runtime::State::Current && kind(&process.kind))
            .map(|process| process.pid.to_string())
            .collect::<Vec<_>>()
            .join(", ")
    };
    let watchers = stale(|kind| matches!(kind, runtime::Kind::IndexWatch));
    let servers = stale(|kind| matches!(kind, runtime::Kind::Mcp));
    if !watchers.is_empty() {
        return Finding::found(
            Check::Processes,
            State::Problem,
            format!("An index watcher (process {watchers}) is still running a build that has been replaced."),
        )
        .cause("A replaced watcher refuses new writes, so indexing has stopped until it restarts.")
        .repair(restart_watcher());
    }
    if !servers.is_empty() {
        return Finding::found(
            Check::Processes,
            State::Warning,
            format!("An agent's Mash connection (process {servers}) is still running a build that has been replaced."),
        )
        .repair("Reconnect Mash in that agent, or restart the agent session.");
    }
    Finding::ok(
        Check::Processes,
        "Every running Mash process is this build.",
    )
}

#[cfg(test)]
mod tests {
    use super::{Agent, Registration, Rerun, connection};
    use std::path::PathBuf;

    const BUILD: &str = "/home/sam/.local/lib/mash/831ad85c/mash";
    const LINK: &str = "/home/sam/.local/bin/mash";

    fn rerun(launcher: Option<&str>, versioned: bool) -> Rerun {
        Rerun {
            this: PathBuf::from(BUILD),
            launcher: launcher.map(PathBuf::from),
            versioned,
        }
    }

    fn said(found: Registration, rerun: &Rerun) -> (String, Option<String>, Option<String>) {
        let finding = connection(Agent::Cursor, found, rerun).expect("a finding");
        (finding.summary, finding.cause, finding.repair)
    }

    #[test]
    fn a_connection_to_another_build_is_repaired_through_the_link() {
        let (summary, _, repair) = said(
            Registration::Stale {
                command: "/home/sam/.local/lib/mash/2f9ef4d9/mash".into(),
            },
            &rerun(Some(LINK), true),
        );
        assert_eq!(
            summary,
            "Cursor's Mash connection runs `/home/sam/.local/lib/mash/2f9ef4d9/mash`, not this copy."
        );
        // The repair Xenia's doctor gave named this build's own folder,
        // which only moved the pin to the next build.
        assert_eq!(
            repair.as_deref(),
            Some("/home/sam/.local/bin/mash init --yes --no-index")
        );
    }

    #[test]
    fn a_connection_to_this_builds_own_file_is_a_finding() {
        let (summary, cause, repair) = said(
            Registration::Pinned {
                command: BUILD.into(),
            },
            &rerun(Some(LINK), true),
        );
        assert_eq!(
            summary,
            "Cursor's Mash connection runs `/home/sam/.local/lib/mash/831ad85c/mash`, this build's own file, not /home/sam/.local/bin/mash."
        );
        assert_eq!(
            cause.as_deref(),
            Some(
                "The next upgrade puts the new build in another folder and leaves the connection on this one, where its writes fail."
            )
        );
        assert_eq!(
            repair.as_deref(),
            Some("/home/sam/.local/bin/mash init --yes --no-index")
        );
    }

    #[test]
    fn a_repair_never_names_a_builds_own_folder() {
        let stale = || Registration::Stale {
            command: "/opt/other/mash".into(),
        };
        let (_, _, repair) = said(stale(), &rerun(None, true));
        assert_eq!(
            repair.as_deref(),
            Some(
                "Run `mash init --yes --no-index` with the `mash` command your installation keeps current, not /home/sam/.local/lib/mash/831ad85c/mash, which the next upgrade leaves behind."
            )
        );
        for rerun in [rerun(Some(LINK), true), rerun(None, true)] {
            let (_, _, repair) = said(stale(), &rerun);
            let repair = repair.unwrap();
            assert!(
                !repair.starts_with(BUILD) && !repair.contains(&format!("{BUILD} init")),
                "{repair}"
            );
        }
        // Not a build in a folder of its own (a developer build, the app's
        // bundled mash): that path is the one to run.
        let plain = Rerun {
            this: PathBuf::from("/Applications/Mash.app/Contents/MacOS/mash"),
            launcher: None,
            versioned: false,
        };
        let (_, _, repair) = said(stale(), &plain);
        assert_eq!(
            repair.as_deref(),
            Some("/Applications/Mash.app/Contents/MacOS/mash init --yes --no-index")
        );
    }

    #[test]
    fn a_current_or_unknown_connection_is_not_a_finding() {
        let rerun = rerun(Some(LINK), true);
        assert!(connection(Agent::ClaudeCode, Registration::Current, &rerun).is_none());
        assert!(connection(Agent::ClaudeCode, Registration::Unknown, &rerun).is_none());
    }
}
