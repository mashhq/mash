//! Connecting `OpenCode`. Its CLI adds an MCP server and a plugin folder to
//! its global config, and adding again replaces; it has no `mcp get`, no
//! remove commands and no marketplace. So what is already there is read
//! from that config by the installation report, and the plugin is a folder
//! Mash writes under its own directory and hands to `opencode plugin -g`.
use std::ffi::OsString;
use std::path::Path;

use super::agents::{display, step_in};
use super::connect::{home, register_by_adding};
use super::{Agent, Step, bundle};
use crate::core::installation;

/// Register `command` as the MCP server, write the plugin folder and
/// register it; the steps are the MCP registration and the plugin.
pub(super) async fn connect(program: &Path, command: &[OsString]) -> (Step, Step) {
    let home = home();
    let home = home.as_deref();
    let (registered, listed) = crate::blocking(|| Ok(installation::connection(Agent::Opencode)))
        .await
        .unwrap_or((false, false));
    let mcp = register_by_adding(Agent::Opencode, program, command, registered, home).await;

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
