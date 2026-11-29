//! Connecting `OpenCode`. Its CLI adds an MCP server and a plugin folder to
//! its global config, and adding again replaces; it has no `mcp get`, no
//! remove commands and no marketplace. So what is already there is read
//! from that config by the installation report, and the plugin is a folder
//! Mash writes under its own directory and hands to `opencode plugin -g`.
use std::ffi::OsString;
use std::path::Path;

use super::agents::{display, step_in};
use super::{Agent, Step, bundle};
use crate::core::installation::{self, Registration};

/// Register `command` as the MCP server, write the plugin folder and
/// register it; the steps are the MCP registration and the plugin.
pub(super) async fn connect(program: &Path, command: &[OsString]) -> (Step, Step) {
    // Run from the home directory, so that a project's own OpenCode config
    // in Mash's working directory is never what the commands act on.
    let home = directories::BaseDirs::new().map(|directories| directories.home_dir().to_path_buf());
    let home = home.as_deref();
    let (registered, listed, registration) = crate::blocking(|| {
        let (registered, listed) = installation::connection(Agent::Opencode);
        Ok((
            registered,
            listed,
            installation::registration(Agent::Opencode),
        ))
    })
    .await
    .unwrap_or((false, false, Registration::Unknown));

    let mut add: Vec<OsString> = ["mcp", "add", "mash", "--"].map(OsString::from).to_vec();
    add.extend(command.iter().cloned());
    let mcp = match registration {
        // `mcp add` replaces the entry, so there is nothing to remove first.
        Registration::Stale { command: stale } => match step_in(program, &add, home).await {
            Step::Done { command } => Step::Replaced { stale, command },
            Step::Failed { command, message } => Step::Stale {
                stale,
                command,
                message,
            },
            other => other,
        },
        Registration::Current | Registration::Unknown if registered => Step::AlreadyPresent,
        Registration::Current | Registration::Unknown => step_in(program, &add, home).await,
    };

    // The folder is rewritten every time: it is Mash's own, and a newer
    // binary may carry newer skills and scripts.
    let written = crate::blocking(|| {
        let directory = bundle::opencode_directory()
            .ok_or_else(|| crate::AppError::configuration("cannot determine the home directory"))?;
        bundle::write_opencode(&directory).map_err(crate::AppError::io)?;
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
