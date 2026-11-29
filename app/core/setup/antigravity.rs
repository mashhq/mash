//! Connecting Antigravity through its `agy` CLI (checked against agy
//! 1.5.19). `agy mcp add` adds or updates a server and `agy plugin install`
//! copies a folder into Antigravity's own plugins directory, replacing an
//! earlier copy; there is no `mcp get` and no marketplace Mash is in. So
//! what is already there is read by the installation report, and the plugin
//! is a folder Mash writes under its own directory for `agy` to copy.
use std::ffi::OsString;
use std::path::Path;

use super::agents::{display, step_in};
use super::connect::{home, register_by_adding};
use super::{Agent, Step, bundle};
use crate::core::installation;

/// Register `command` as the MCP server, write the plugin folder and have
/// `agy` install it; the steps are the MCP registration and the plugin.
pub(super) async fn connect(program: &Path, command: &[OsString]) -> (Step, Step) {
    let home = home();
    let home = home.as_deref();
    let (registered, current) = crate::blocking(|| {
        let (registered, _) = installation::connection(Agent::Antigravity);
        Ok((registered, installation::antigravity_plugin_current()))
    })
    .await
    .unwrap_or((false, false));
    let mcp = register_by_adding(Agent::Antigravity, program, command, registered, home, &[]).await;

    // The folder is rewritten every time: it is Mash's own. Antigravity
    // loads its copy, so that is installed again whenever it differs from
    // what this binary writes. A copy the person disabled stays disabled.
    let written = crate::blocking(|| {
        let directory = bundle::directory(bundle::Kind::Antigravity)
            .ok_or_else(|| crate::AppError::configuration("cannot determine the home directory"))?;
        bundle::write(bundle::Kind::Antigravity, &directory).map_err(crate::AppError::io)?;
        Ok(directory)
    })
    .await;
    let plugin = match written {
        Ok(_) if current => Step::AlreadyPresent,
        Ok(directory) => {
            let arguments = [
                "plugin".into(),
                "install".into(),
                directory.into_os_string(),
            ];
            step_in(program, &arguments, home).await
        }
        Err(error) => Step::Failed {
            command: display(Path::new("mash"), &["init".into()]),
            message: format!(
                "could not write Mash's plugin folder for Antigravity: {}",
                error.error.message
            ),
        },
    };
    (mcp, plugin)
}
