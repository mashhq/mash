//! Connecting Cursor, the one agent whose own files Mash writes.
//!
//! Cursor's CLI (checked against cursor-agent 2026.11.22) has no command
//! that registers an MCP server and none that installs a plugin, so the
//! rule that `mash init` connects an agent only through its own commands
//! has this one stated exception, limited to Mash's own entries: the
//! `mash` server in `~/.cursor/mcp.json` ([`mcp`]), and the folder
//! `~/.cursor/plugins/local/mash`, a copy of the plugin Mash writes under
//! its own directory. The CLI is used for one thing when it is there:
//! `cursor-agent mcp enable mash`, because Cursor loads a user-level server
//! only once it is approved. So Cursor is connected without its CLI too.
use std::ffi::{OsStr, OsString};
use std::path::Path;

use super::agents::{locate, step_in};
use super::{Agent, Step, bundle};
use crate::core::installation::{self, Registration};

pub(in crate::core) mod mcp;

/// How the server is approved by hand.
const APPROVE: &str = "run `cursor-agent mcp enable mash`, or approve mash in Cursor's settings";

/// Whether Cursor is on this machine although its CLI is not on PATH: the
/// editor's `cursor` command is, or Cursor's own directory exists. With
/// `only`, a test's stand-in for the search path, just that path is asked.
pub(super) fn installed(only: Option<&OsStr>) -> bool {
    locate("cursor", only).is_some()
        || (only.is_none()
            && installation::cursor_places().is_some_and(|places| places.root.is_dir()))
}

/// Write the MCP entry and the plugin folder, and have the CLI at `cli`,
/// when there is one, approve the server. The steps are the MCP
/// registration and the plugin; the note is what is left for the person.
pub(super) async fn connect(
    cli: Option<&Path>,
    command: &[OsString],
) -> (Step, Step, Option<String>) {
    let retry = || "mash init".to_owned();
    let Some(places) = installation::cursor_places() else {
        let failed = || Step::Failed {
            command: retry(),
            message: "cannot determine the home directory".to_owned(),
        };
        return (failed(), failed(), None);
    };
    let (registered, registration) = crate::blocking(|| {
        let (registered, _) = installation::connection(Agent::Cursor);
        Ok((registered, installation::registration(Agent::Cursor)))
    })
    .await
    .unwrap_or((false, Registration::Unknown));
    let write = {
        let (path, command) = (places.mcp.clone(), command.to_vec());
        move || Ok(mcp::register(&path, &command))
    };
    let entry = format!("write the \"mash\" server in {}", places.mcp.display());
    let mcp = match registration {
        Registration::Stale { command: stale } | Registration::Pinned { command: stale } => {
            match flat(crate::blocking(write).await) {
                Ok(()) => Step::Replaced {
                    stale,
                    command: entry,
                },
                Err(message) => Step::Stale {
                    stale,
                    command: retry(),
                    message,
                },
            }
        }
        // An entry Mash cannot judge (a URL, a variable in its command) is
        // someone's own and stays.
        Registration::Current | Registration::Unknown if registered => Step::AlreadyPresent,
        Registration::Current | Registration::Unknown => match flat(crate::blocking(write).await) {
            Ok(()) => Step::Done { command: entry },
            Err(message) => Step::Failed {
                command: retry(),
                message,
            },
        },
    };
    let note = match &mcp {
        Step::Done { .. } | Step::Replaced { .. } => approve(cli).await,
        _ => None,
    };

    // Mash's own folder is rewritten every time; Cursor loads its copy,
    // which is replaced whenever it differs from what this binary writes.
    let copied = crate::blocking(move || {
        let directory = bundle::directory(bundle::Kind::Cursor)
            .ok_or_else(|| crate::AppError::configuration("cannot determine the home directory"))?;
        bundle::write(bundle::Kind::Cursor, &directory).map_err(crate::AppError::io)?;
        if bundle::condition(bundle::Kind::Cursor, &places.plugin) == bundle::Condition::Current {
            return Ok(None);
        }
        bundle::copy(bundle::Kind::Cursor, &directory, &places.plugin)
            .map_err(crate::AppError::io)?;
        Ok(Some(format!(
            "copy {} to {}",
            directory.display(),
            places.plugin.display()
        )))
    })
    .await;
    let plugin = match copied {
        Ok(None) => Step::AlreadyPresent,
        Ok(Some(command)) => Step::Done { command },
        Err(error) => Step::Failed {
            command: retry(),
            message: format!(
                "could not write Mash's plugin folder for Cursor: {}",
                error.error.message
            ),
        },
    };
    (mcp, plugin, note)
}

fn flat(result: Result<Result<(), String>, crate::AppError>) -> Result<(), String> {
    result.unwrap_or_else(|error| Err(error.error.message))
}

/// Approve the server through the CLI, from the home directory. Its
/// failure (signed out, a locked keychain) leaves the entry in place, so
/// it is a note and not a failed connection.
async fn approve(cli: Option<&Path>) -> Option<String> {
    let Some(cli) = cli else {
        return Some(format!(
            "cursor: Cursor loads the Mash MCP server once you approve it. When Cursor shows mash as needing approval, {APPROVE}."
        ));
    };
    let home = super::connect::home();
    let arguments = ["mcp", "enable", "mash"].map(OsString::from);
    match step_in(cli, &arguments, home.as_deref()).await {
        Step::Failed { message, .. } => Some(format!(
            "cursor: the Mash MCP server is written, but `cursor-agent mcp enable mash` could not approve it ({message}). Cursor loads the server once it is approved: {APPROVE}."
        )),
        _ => None,
    }
}

/// Take Mash's `mash` server out of Cursor's `mcp.json`.
pub(in crate::core) fn unregister() -> Result<(), String> {
    let places = installation::cursor_places().ok_or("cannot determine the home directory")?;
    mcp::unregister(&places.mcp).map(|_| ())
}
