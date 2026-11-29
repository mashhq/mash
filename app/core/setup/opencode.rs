//! Connecting `OpenCode`. Its CLI adds an MCP server and a plugin folder to
//! its global config, and adding again replaces; it has no `mcp get`, no
//! remove commands and no marketplace. So what is already there is read
//! from that config by the installation report, and the plugin is a folder
//! Mash writes under its own directory and hands to `opencode plugin -g`.
//!
//! `OpenCode` 2 keeps the config but changes both commands: `mcp add` writes
//! to the project unless given `--global`, and `plugin add` takes only a
//! package, for a plugin API Mash's plugin is not written for. So there the
//! server is registered and the plugin step says why it was left out.
use std::ffi::OsString;
use std::path::Path;

use super::agents::{answer, display, step_in};
use super::connect::{home, register_by_adding};
use super::{Agent, Step, bundle};
use crate::core::installation;

const NO_PLUGIN: &str = "OpenCode 2 has a new plugin API that Mash's plugin is not written for yet, so its skills and recall were not added. The search tools work through the mash server.";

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

/// Register `command` as the MCP server, write the plugin folder and
/// register it; the steps are the MCP registration and the plugin.
pub(super) async fn connect(program: &Path, command: &[OsString]) -> (Step, Step) {
    let home = home();
    let home = home.as_deref();
    let (registered, listed) = crate::blocking(|| Ok(installation::connection(Agent::Opencode)))
        .await
        .unwrap_or((false, false));
    // An unreadable version is taken for the first: its commands fail
    // loudly on a later one, where the later one's would not on it.
    let second = answer(program, &["--version"])
        .await
        .and_then(|version| major(&version))
        .is_some_and(|major| major >= 2);
    let flags: &[&str] = if second { &["--global"] } else { &[] };
    let mcp = register_by_adding(Agent::Opencode, program, command, registered, home, flags).await;
    if second {
        let command = display(program, &["plugin".into(), "add".into()]);
        let message = NO_PLUGIN.to_owned();
        return (mcp, Step::Failed { command, message });
    }

    // The folder is rewritten every time: it is Mash's own, and a newer
    // binary may carry newer skills and scripts.
    let written = crate::blocking(|| {
        let directory = bundle::directory(bundle::Kind::Opencode)
            .ok_or_else(|| crate::AppError::configuration("cannot determine the home directory"))?;
        bundle::write(bundle::Kind::Opencode, &directory).map_err(crate::AppError::io)?;
        Ok(directory)
    })
    .await;
    let plugin = match written {
        Ok(_) if listed => Step::AlreadyPresent,
        Ok(directory) => {
            let arguments = ["plugin".into(), "-g".into(), directory.into_os_string()];
            step_in(program, &arguments, home).await
        }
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

#[cfg(test)]
mod tests {
    #[test]
    fn opencode_major_version_is_read_from_either_releases_output() {
        assert_eq!(super::major("1.18.10\n"), Some(1));
        assert_eq!(super::major("opencode v2.4.1\n"), Some(2));
        assert_eq!(super::major("0.0.0-dev-202611170722"), Some(0));
        assert_eq!(super::major("unknown"), None);
    }
}
