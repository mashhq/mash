//! `mash mcp`: a front that holds the agent's stdio session and forwards MCP
//! to a back end, the installed `mash` serving in the internal
//! `__mcp-back-end` mode. When the installed program changes, the front lets
//! calls already running finish, starts the new program, and tells the
//! client its tools changed; the session survives the upgrade.
//!
//! The front reads no configuration and knows no tool but its own
//! `mash_call`. A front started days ago serves every newer back end, so
//! what passes between them is a contract (`crates/mash-mcp/front.json`,
//! `docs/internal/mcp-front.md`) that may grow but never change.
use crate::{AppError, Offered, Paths};
use futures_util::{FutureExt, future::BoxFuture};
use serde_json::{Value, json};
use std::ffi::OsString;
use std::sync::OnceLock;
use std::time::Duration;

mod back_end;
mod message;
mod program;
mod session;

/// The argument that starts `mash` as a back end. Not part of the command
/// line people use.
pub const BACK_END: &str = "__mcp-back-end";
/// How long a back end may take to answer `initialize`.
const START_BOUND: Duration = Duration::from_secs(20);
/// The tool the front owns.
const MASH_CALL: &str = "mash_call";

static IS_BACK_END: OnceLock<bool> = OnceLock::new();

/// The command line to run when `arguments` start a back end: the same as
/// `mash mcp` with the options that followed. `None` for any other command
/// line. Marks this process as a back end.
pub fn back_end_arguments(arguments: impl IntoIterator<Item = OsString>) -> Option<Vec<OsString>> {
    let mut arguments = arguments.into_iter();
    let program = arguments.next()?;
    let first = arguments.next()?;
    if first != BACK_END {
        return None;
    }
    let _ = IS_BACK_END.set(true);
    Some(
        [program, OsString::from("mcp")]
            .into_iter()
            .chain(arguments)
            .collect(),
    )
}

/// Whether this process serves the tools itself, as a back end, rather
/// than fronting for one.
pub fn is_back_end() -> bool {
    IS_BACK_END.get().copied().unwrap_or(false)
}

/// The arguments a back end is started with: the internal mode, then only
/// the options the contract lists.
fn launch(paths: &Paths, offered: Offered) -> Vec<OsString> {
    let mut arguments = vec![OsString::from(BACK_END)];
    if offered == Offered::Lean {
        arguments.push("--lean".into());
    }
    if let Some(config) = &paths.config {
        arguments.extend(["--config".into(), config.clone().into_os_string()]);
    }
    if let Some(models) = &paths.models_dir {
        arguments.extend(["--models-dir".into(), models.clone().into_os_string()]);
    }
    arguments
}

/// `mash_call`'s definition, as every `tools/list` answer carries it. Its
/// name and schema never change: fronts already running advertise them.
fn mash_call_tool() -> Value {
    json!({
        "name": MASH_CALL,
        "title": "Call a Mash tool",
        "description": "Call a Mash tool by name, including one added or changed since this session listed its tools. Call help through it for the current tools and their parameters.",
        "inputSchema": {
            "type": "object",
            "properties": {
                "tool": {"type": "string", "description": "The tool's name, as help lists it."},
                "arguments": {"type": "object", "description": "The tool's arguments; omit when it takes none."}
            },
            "required": ["tool"],
            "additionalProperties": false
        },
        "annotations": {"readOnlyHint": false, "destructiveHint": true, "openWorldHint": false}
    })
}

/// Serves the agent's session on standard input and output, through back
/// ends, until the agent disconnects.
pub fn run(paths: &Paths, offered: Offered) -> BoxFuture<'static, Result<(), AppError>> {
    let arguments = launch(paths, offered);
    session::Session::new(program::Program::installed(), arguments)
        .serve()
        .boxed()
}

#[cfg(test)]
mod tests;
