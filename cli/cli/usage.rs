//! `mash usage on|off|clear`, and recording each command this program runs in
//! the usage log. Mash only keeps the log; it is a plain SQLite file to query
//! with any SQLite tool. A command is recorded once, here at its boundary, with the arguments
//! Clap parsed. `mash mcp` and `mash dash` are not recorded as commands: they
//! are servers, and record each tool call or request they serve instead.
use std::ffi::OsString;
use std::io::IsTerminal;
use std::path::PathBuf;

use clap::{ArgMatches, CommandFactory, Subcommand};
use serde::Serialize;

use super::{Cli, Response};
use crate::AppError;
use crate::usage::{self, Started, Surface};

#[derive(Debug, Clone, Subcommand)]
pub(super) enum UsageCommand {
    /// Delete every recorded call, here and in the Mash service's log of
    /// history reads. Asks first in a terminal.
    Clear {
        /// Delete without asking.
        #[arg(short = 'y', long)]
        yes: bool,
    },
    /// Record calls again (the default).
    On,
    /// Stop recording calls; what is recorded stays until cleared.
    Off,
}

/// What a `mash usage` command answers.
#[derive(Debug, Serialize)]
#[serde(untagged)]
pub(crate) enum Answer {
    Cleared {
        deleted: u64,
        /// Events deleted from the Mash service's usage log, when this
        /// computer is connected to a service.
        #[serde(skip_serializing_if = "Option::is_none")]
        service_deleted: Option<u64>,
    },
    Recording {
        recording: bool,
        path: String,
    },
}

/// Run a `mash usage` command.
pub(super) async fn run(cli: &Cli, command: &UsageCommand) -> Result<Response, AppError> {
    let configuration = cli.paths().configuration()?;
    let answer = match command {
        UsageCommand::Clear { yes } => {
            if !yes && !confirm_clear()? {
                return Ok(Response::Usage(Answer::Cleared {
                    deleted: 0,
                    service_deleted: None,
                }));
            }
            let deleted = usage::clear(&configuration)?;
            // The service keeps its own log of the reads it answered.
            let service = crate::config::load(Some(&configuration))
                .ok()
                .and_then(|resolved| resolved.shared);
            let service_deleted = match service {
                Some(service) => Some(crate::shared::client::clear_usage(&service).await?),
                None => None,
            };
            Answer::Cleared {
                deleted,
                service_deleted,
            }
        }
        UsageCommand::On | UsageCommand::Off => {
            let on = matches!(command, UsageCommand::On);
            usage::set_enabled(&configuration, on)?;
            Answer::Recording {
                recording: usage::enabled(&configuration)?,
                path: usage::path_for(&configuration).display().to_string(),
            }
        }
    };
    Ok(Response::Usage(answer))
}

fn confirm_clear() -> Result<bool, AppError> {
    if !std::io::stdin().is_terminal() || !std::io::stderr().is_terminal() {
        return Err(AppError::usage(
            "mash usage clear deletes every recorded call and the service's log of history reads; pass --yes to confirm",
        ));
    }
    eprint!(
        "Delete every recorded call from this computer's usage log, and the Mash service's log of history reads? This cannot be undone. [y/N] "
    );
    let mut answer = String::new();
    std::io::stdin()
        .read_line(&mut answer)
        .map_err(AppError::io)?;
    Ok(matches!(answer.trim(), "y" | "Y" | "yes"))
}

/// A command being recorded: when it started, what it was, and where its log
/// lives.
pub(crate) struct Pending {
    started: Started,
    configuration: PathBuf,
    tool: String,
    arguments: serde_json::Value,
}

/// Start recording the command `arguments` names, unless it is a server
/// (`mcp`, `dash`), `usage` itself, `uninstall`, or does not parse.
pub(crate) fn start(arguments: &[OsString]) -> Option<Pending> {
    let started = Started::now();
    let mut command = Cli::command();
    let matches = command.try_get_matches_from_mut(arguments).ok()?;
    let mut names = Vec::new();
    let mut fields = serde_json::Map::new();
    let mut level = &matches;
    loop {
        collect(level, &command, &mut fields);
        match level.subcommand() {
            Some((name, next)) => {
                names.push(name.to_owned());
                command = command.find_subcommand(name)?.clone();
                level = next;
            }
            None => break,
        }
    }
    let command = names.first().map(String::as_str);
    if matches!(command, Some("usage" | "uninstall")) {
        return None;
    }
    let configuration = matches
        .get_one::<PathBuf>("config")
        .cloned()
        .map_or_else(crate::config::default_path, Ok)
        .ok()?;
    usage::resume_delivery(&configuration);
    if matches!(command, Some("mcp" | "dash")) {
        return None;
    }
    Some(Pending {
        started,
        configuration,
        tool: names.join(" "),
        arguments: serde_json::Value::Object(fields),
    })
}

/// Every argument given at one level, by its name, as text. Clap also lists
/// the group it makes for each flattened set of arguments, named for its
/// Rust struct (`SearchArguments`); those are not arguments and are skipped.
fn collect(
    matches: &ArgMatches,
    command: &clap::Command,
    fields: &mut serde_json::Map<String, serde_json::Value>,
) {
    for id in matches.ids() {
        let name = id.as_str();
        if command.get_groups().any(|group| group.get_id() == id) {
            continue;
        }
        if matches.value_source(name) != Some(clap::parser::ValueSource::CommandLine) {
            continue;
        }
        let Ok(Some(raw)) = matches.try_get_raw(name) else {
            continue;
        };
        let values: Vec<serde_json::Value> = raw
            .map(|value| serde_json::Value::String(value.to_string_lossy().into_owned()))
            .collect();
        let value = match values.len() {
            0 => serde_json::Value::Bool(true),
            1 => values.into_iter().next().unwrap_or(serde_json::Value::Null),
            _ => serde_json::Value::Array(values),
        };
        fields.insert(name.to_owned(), value);
    }
}

impl Pending {
    /// Record the command's outcome, how many bytes it printed, the printed
    /// JSON, from which the writer notes what the command returned, and what
    /// the core noted in `trace`.
    pub(crate) fn finish(
        self,
        result: &Result<Response, AppError>,
        bytes: Option<u64>,
        printed: Option<String>,
        trace: &usage::Trace,
    ) {
        let mut call = self.started.call(Surface::Cli, &self.tool, self.arguments);
        call.traced(trace);
        call.client = usage::client_from_environment();
        call.caller_session = usage::caller_session_from_environment();
        call.response_bytes = bytes;
        call.response = printed.map(usage::Returned::Text);
        match result {
            Ok(Response::Operation(response) | Response::Setup(response)) => {
                call.answered(response);
            }
            Ok(Response::Streamed { results }) => call.result_count = Some(*results),
            Ok(_) => {}
            Err(error) => call.fail(error),
        }
        usage::record(&self.configuration, call);
    }
}
