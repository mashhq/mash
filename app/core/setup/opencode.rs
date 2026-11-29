//! Connecting `OpenCode`. Its CLI adds an MCP server to its global config
//! (`mcp add --global`), and adding again replaces; it has no `mcp get` and
//! no command that removes a server. Its plugins are packages, not folders:
//! `opencode plugin add` installs Mash's small one (`plugins/mash/opencode`)
//! from the repository `--marketplace` names, which needs network access.
//! That package reads the skills and runs the scripts of the folder Mash
//! writes under its own directory, so they match this binary.
//!
//! This is `OpenCode` 2. `OpenCode` 1 had another plugin API, for which Mash
//! has no plugin: there the server is registered, with that version's
//! command, and the plugin step says to upgrade.
use std::ffi::OsString;
use std::path::Path;

use super::agents::{answer, display, step_in};
use super::connect::{home, register_by_adding};
use super::{Agent, Step, bundle};
use crate::core::installation;

const NEEDS_TWO: &str = "Mash's plugin needs OpenCode 2 or later, and this is OpenCode 1. Upgrade OpenCode, then run `mash init` again. The search tools work meanwhile.";

/// What `opencode plugin add` is given for `marketplace`, a GitHub
/// `OWNER/REPO` with an optional `#REF`; the default branch is followed
/// otherwise, as the other agents' marketplaces are.
fn package(marketplace: &str) -> Option<String> {
    let (repository, reference) = marketplace.split_once('#').unwrap_or((marketplace, "main"));
    let mut parts = repository.split('/');
    let plain = |part: Option<&str>| {
        part.is_some_and(|part| {
            !part.is_empty()
                && part
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
        })
    };
    let named = plain(parts.next()) && plain(parts.next()) && parts.next().is_none();
    (named && !reference.is_empty()).then(|| {
        format!(
            "github:{repository}#{reference}{}",
            installation::opencode::PACKAGE
        )
    })
}

/// The major version in what `opencode --version` prints: `1.18.10`, or
/// `opencode v2.4.1`.
fn major(version: &str) -> Option<u32> {
    let start = version.find(|character: char| character.is_ascii_digit())?;
    let digits: String = version[start..]
        .chars()
        .take_while(char::is_ascii_digit)
        .collect();
    digits.parse().ok()
}

/// Register `command` as the MCP server, write the plugin folder and have
/// `OpenCode` install the package; the steps are the MCP registration and
/// the plugin.
pub(super) async fn connect(
    program: &Path,
    command: &[OsString],
    marketplace: &str,
) -> (Step, Step) {
    let home = home();
    let home = home.as_deref();
    let (registered, listed) = crate::blocking(|| Ok(installation::connection(Agent::Opencode)))
        .await
        .unwrap_or((false, false));
    // An unreadable version is taken for a current one.
    let first = answer(program, &["--version"], home)
        .await
        .and_then(|version| major(&version))
        .is_some_and(|major| major < 2);
    let flags: &[&str] = if first { &[] } else { &["--global"] };
    let mcp = register_by_adding(Agent::Opencode, program, command, registered, home, flags).await;
    if first {
        let command = display(program, &["upgrade".into()]);
        let message = NEEDS_TWO.to_owned();
        return (mcp, Step::Failed { command, message });
    }

    // The folder is rewritten every time: it is Mash's own, and a newer
    // binary may carry newer skills and scripts.
    let written = crate::blocking(|| {
        let directory = bundle::directory(bundle::Kind::Opencode)
            .ok_or_else(|| crate::AppError::configuration("cannot determine the home directory"))?;
        bundle::write(bundle::Kind::Opencode, &directory).map_err(crate::AppError::io)
    })
    .await;
    let plugin = match written {
        Ok(()) if listed => Step::AlreadyPresent,
        Ok(()) => add_package(program, marketplace, home).await,
        Err(error) => Step::Failed {
            command: display(Path::new("mash"), &["init".into()]),
            message: format!(
                "could not write Mash's plugin folder for OpenCode: {}",
                error.error.message
            ),
        },
    };
    (mcp, plugin)
}

/// Have `OpenCode` install the package.
async fn add_package(program: &Path, marketplace: &str, home: Option<&Path>) -> Step {
    match package(marketplace) {
        Some(package) => {
            step_in(
                program,
                &["plugin".into(), "add".into(), package.into()],
                home,
            )
            .await
        }
        None => Step::Failed {
            command: display(program, &["plugin".into(), "add".into()]),
            message: format!(
                "OpenCode installs Mash's plugin from a GitHub repository, and --marketplace {marketplace} is not OWNER/REPO."
            ),
        },
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn opencode_package_is_named_from_the_marketplace_repository() {
        assert_eq!(
            super::package("mashhq/mash").as_deref(),
            Some("github:mashhq/mash#main::path:plugins/mash/opencode")
        );
        assert_eq!(
            super::package("me/fork#work/try").as_deref(),
            Some("github:me/fork#work/try::path:plugins/mash/opencode")
        );
        for other in [
            "https://example.test/x.git",
            "/tmp/mash",
            "mashhq",
            "a/b/c",
            "a/b#",
        ] {
            assert_eq!(super::package(other), None, "{other}");
        }
    }

    #[test]
    fn opencode_major_version_is_read_from_either_releases_output() {
        assert_eq!(super::major("1.18.10\n"), Some(1));
        assert_eq!(super::major("opencode v2.4.1\n"), Some(2));
        assert_eq!(super::major("0.0.0-dev-202611170722"), Some(0));
        assert_eq!(super::major("unknown"), None);
    }
}
