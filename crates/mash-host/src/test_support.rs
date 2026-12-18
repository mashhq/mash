//! What the tests of this crate and of `mash-app` start a service with.
use super::InsightsAnswers;
#[cfg(unix)]
use super::{Host, Platform, SETTINGS};

/// Reads the readiness check's answers for these tests by the fields that
/// say what they answer. Mash reads them with its own types instead
/// (`mash_app::core::insights`), whose tests read the same answers.
pub const ANSWERS: InsightsAnswers = InsightsAnswers {
    request: |options| match options["action"].as_str() {
        Some("preview") => Ok(("a preview", options.clone())),
        Some("prepare") => Ok(("a preparation", options.clone())),
        _ => Err("not a request of the check".to_owned()),
    },
    answers: |options, result, revision| {
        let answered = match options["action"].as_str() {
            Some("preview") => result["source_revision"] == revision,
            Some("prepare") => result["kind"] == "prepare" && result["source_revision"] == revision,
            _ => false,
        };
        if answered {
            Ok(())
        } else {
            Err("it answered a different request".to_owned())
        }
    },
};

/// A host whose container runtime is a script: it records each call and
/// answers the way `behaviour` says for the calls named in it.
#[cfg(unix)]
pub struct Fixture {
    pub root: tempfile::TempDir,
    pub host: Host,
}

#[cfg(unix)]
impl Fixture {
    /// `programs` are the runtimes on the PATH; `failing` is a shell pattern
    /// of argument lists that exit unsuccessfully.
    pub fn new(programs: &[&str], failing: &str) -> Self {
        use std::os::unix::fs::PermissionsExt;
        let root = tempfile::tempdir().unwrap();
        let tools = root.path().join("tools");
        std::fs::create_dir(&tools).unwrap();
        for program in programs {
            let script = format!(
                "#!/bin/sh\necho \"{program} $*\" >> \"{log}\"\ncase \"$*\" in {failing}) exit 1 ;; esac\n",
                log = root.path().join("calls").display(),
            );
            let path = tools.join(program);
            std::fs::write(&path, script).unwrap();
            std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
        }
        let host = Host {
            directory: root.path().join("service"),
            path: tools.into_os_string(),
            tokens: root.path().join("node.env"),
            first_port: || 8787,
            // A system where a new service runs in containers.
            platform: Platform::Windows,
            preferred: None,
            supervisor: false,
            service_name: None,
            owner_program: root.path().join("tools/mash"),
            server_program: root.path().join("tools/mash-server"),
            annotation: || None,
            insights: ANSWERS,
        };
        Self { root, host }
    }

    pub fn calls(&self) -> Vec<String> {
        std::fs::read_to_string(self.root.path().join("calls"))
            .unwrap_or_default()
            .lines()
            .map(str::to_owned)
            .collect()
    }

    pub fn settings(&self) -> String {
        std::fs::read_to_string(self.host.directory.join(SETTINGS)).unwrap()
    }
}
