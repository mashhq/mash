//! Mash's local usage log: one row for every tool or command call, with its
//! arguments, outcome and timing, in `usage.sqlite3` beside the configuration.
//!
//! Each surface records its own calls once, at its boundary: the CLI for each
//! command it runs, the MCP server for each tool call, the dashboard for each
//! request that searches or reads history. Recording never slows or fails a
//! call: rows go through a bounded channel to one writer thread, and a full
//! channel drops the row and counts the drop. The log stays on this machine;
//! it is never published, exported or synced. Its rows are kept for the
//! configuration's `[usage] retention_days` (90 by default), until `forget`
//! removes what they name, or until the person clears them.
//!
//! The log in Mash's own directory belongs to the `mash` program alone: see
//! `location`. A test records beside a configuration it names, or nowhere.
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

use crate::AppError;
use crate::core::Response;

mod location;
mod references;
mod retention;
mod store;
pub(crate) mod trace;
mod writer;

pub use location::claim_home_log;
pub use retention::{Forgotten, forget};
pub use store::{clear, enabled, set_enabled};
pub use trace::{Details, Trace};

/// The file name of the log, beside the client configuration.
pub const FILE_NAME: &str = "usage.sqlite3";

/// Where a call came from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Surface {
    Cli,
    Mcp,
    Dashboard,
}

impl Surface {
    const fn as_str(self) -> &'static str {
        match self {
            Self::Cli => "cli",
            Self::Mcp => "mcp",
            Self::Dashboard => "dashboard",
        }
    }
}

/// How a call ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Outcome {
    Ok,
    Error,
    /// The call answered, but asked to be retried (an index still catching up).
    Incomplete,
}

impl Outcome {
    const fn as_str(self) -> &'static str {
        match self {
            Self::Ok => "ok",
            Self::Error => "error",
            Self::Incomplete => "incomplete",
        }
    }
}

/// One recorded call.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Call {
    /// Opaque ID shared with the service's usage event, when available.
    #[serde(default)]
    pub call_id: Option<String>,
    /// When the call started, in milliseconds since the Unix epoch.
    pub at_ms: i64,
    pub surface: Surface,
    /// The program that made the call: an MCP client's name, the agent a
    /// command ran under, or a browser family.
    pub client: Option<String>,
    /// The MCP client's version, from its handshake.
    pub client_version: Option<String>,
    /// The tool, command or dashboard route.
    pub tool: String,
    /// The call's arguments as given, with recognizable credentials masked.
    pub arguments: serde_json::Value,
    pub outcome: Outcome,
    pub error_kind: Option<String>,
    pub error_message: Option<String>,
    pub duration_ms: u64,
    pub result_count: Option<u64>,
    pub response_bytes: Option<u64>,
    /// Groups the calls of one MCP connection.
    pub session: Option<String>,
    pub process_id: u32,
    /// The Mash build that served the call.
    pub build: String,
    /// The working directory, which names the project a command ran in.
    pub cwd: Option<String>,
    /// This machine: its node ID in a shared index, or else its host name.
    pub node: Option<String>,
    /// The operating system and processor, as `linux-x86_64`.
    pub platform: String,
    /// The calling agent's own ID for its session, when its environment
    /// gives one: the chat the call was made from.
    pub caller_session: Option<String>,
    /// What the core noted while it served the call.
    #[serde(skip)]
    pub details: Option<Details>,
    /// The response, when the surface has it. The writer reads references to
    /// what the call returned from it, off the caller's path, and never
    /// stores the response itself.
    #[serde(skip)]
    pub response: Option<Returned>,
}

/// A call's response, as the surface holds it.
#[derive(Debug, Clone, PartialEq)]
pub enum Returned {
    /// JSON text, as the CLI printed it.
    Text(String),
    /// Structured JSON, as an MCP tool result carries it.
    Json(serde_json::Value),
}

/// Marks when a call started; [`Started::call`] turns it into a row.
#[derive(Debug, Clone, Copy)]
pub struct Started {
    at: SystemTime,
    clock: Instant,
}

impl Started {
    #[must_use]
    pub fn now() -> Self {
        Self {
            at: SystemTime::now(),
            clock: Instant::now(),
        }
    }

    /// A successful call of `tool` with `arguments`, timed from this start.
    #[must_use]
    pub fn call(self, surface: Surface, tool: &str, arguments: serde_json::Value) -> Call {
        let at_ms = self.at.duration_since(UNIX_EPOCH).map_or(0, |since| {
            i64::try_from(since.as_millis()).unwrap_or(i64::MAX)
        });
        Call {
            call_id: call_id(),
            at_ms,
            surface,
            client: None,
            client_version: None,
            tool: tool.to_owned(),
            arguments,
            outcome: Outcome::Ok,
            error_kind: None,
            error_message: None,
            duration_ms: u64::try_from(self.clock.elapsed().as_millis()).unwrap_or(u64::MAX),
            result_count: None,
            response_bytes: None,
            session: None,
            process_id: std::process::id(),
            build: crate::build_revision().to_owned(),
            cwd: std::env::current_dir()
                .ok()
                .map(|directory| directory.display().to_string()),
            node: None,
            platform: format!("{}-{}", std::env::consts::OS, std::env::consts::ARCH),
            caller_session: None,
            details: None,
            response: None,
        }
    }
}

impl Call {
    /// Mark the call failed with `error`.
    pub fn fail(&mut self, error: &AppError) {
        self.outcome = Outcome::Error;
        self.error_kind = serde_json::to_value(error.error.kind)
            .ok()
            .and_then(|kind| kind.as_str().map(str::to_owned));
        self.error_message = Some(error.error.message.clone());
    }

    /// Keep what the core noted in `trace` while it served the call.
    pub fn traced(&mut self, trace: &Trace) {
        self.call_id.clone_from(&trace.call_id);
        let mut details = trace.take();
        self.node = details.node.take();
        self.details = Some(details);
    }

    /// Take the outcome and result count from a core response.
    pub fn answered(&mut self, response: &Response) {
        if let Some(error) = response.failure() {
            self.fail(error);
        } else if response.needs_retry() {
            self.outcome = Outcome::Incomplete;
        }
        self.result_count = result_count(response);
    }
}

/// An independent random ID, with no machine, history or credential data.
/// Failure to obtain randomness must not fail the call being diagnosed.
fn call_id() -> Option<String> {
    let mut bytes = [0; 16];
    getrandom::fill(&mut bytes).ok()?;
    Some(hex::encode(bytes))
}

/// How many results a response carries, for the responses that list some.
#[must_use]
pub fn result_count(response: &Response) -> Option<u64> {
    let length = match response {
        Response::Search(search) => match &search.results {
            crate::search_results::Results::Chats(chats) => chats.len(),
            crate::search_results::Results::Messages(messages) => messages.len(),
        },
        Response::ListChats(listing) => listing.chats.len(),
        Response::Records(page) => page.records.len(),
        _ => return None,
    };
    u64::try_from(length).ok()
}

/// The log beside the selected client configuration.
#[must_use]
pub fn path_for(configuration: &Path) -> PathBuf {
    configuration.with_file_name(FILE_NAME)
}

/// Queue `call` for the log beside `configuration`. Never blocks and never fails:
/// a call that cannot be queued is dropped and counted. `MASH_USAGE=0` turns
/// recording off for the whole process (the per-log setting is
/// [`set_enabled`]), and a process that has not claimed the log in Mash's
/// own directory ([`claim_home_log`]) records nothing there.
pub fn record(configuration: &Path, mut call: Call) {
    if off_by_environment() || !location::kept(configuration) {
        return;
    }
    scrub(&mut call);
    writer::submit(configuration.to_path_buf(), call);
}

/// Wait up to `timeout` for every queued call to be written. Processes call
/// this before they exit; `false` means the writer did not finish in time.
pub fn flush(timeout: Duration) -> bool {
    writer::flush(timeout)
}

fn off_by_environment() -> bool {
    std::env::var_os("MASH_USAGE").is_some_and(|value| value == "0" || value == "off")
}

fn environment(name: &str) -> Option<String> {
    let value = std::env::var_os(name)?.to_string_lossy().trim().to_owned();
    (!value.is_empty()).then_some(value)
}

/// The agent a command runs under, when its environment says so. `MASH_CLIENT`
/// names a caller explicitly (Raycast sets it); Claude Code sets `CLAUDECODE`
/// and Codex `CODEX_THREAD_ID` for the commands they run.
#[must_use]
pub fn client_from_environment() -> Option<String> {
    environment("MASH_CLIENT").or_else(|| {
        if environment("CLAUDECODE").as_deref() == Some("1") {
            Some("claude-code".to_owned())
        } else {
            environment("CODEX_THREAD_ID").map(|_| "codex".to_owned())
        }
    })
}

/// The calling agent's own ID for the session this process runs under:
/// Claude Code and Codex give it to the commands and MCP servers they start.
/// It is the ID their history files carry, so it names the calling chat.
#[must_use]
pub fn caller_session_from_environment() -> Option<String> {
    environment("CLAUDE_CODE_SESSION_ID").or_else(|| environment("CODEX_THREAD_ID"))
}

/// Tell the Mash service who this process reads history for, for the
/// service's own usage log: the surface, or Raycast or the desktop app when
/// `MASH_CLIENT` names them; `client` is an MCP client's name and version
/// from its handshake, else the agent the environment names. The calling
/// agent's session is sent from a command or an MCP server, never from the
/// dashboard, which outlives the chat that may have started it.
pub fn name_caller(surface: Surface, client: Option<(String, String)>) {
    use mash_model::caller::{Caller, Kind};
    let named = environment("MASH_CLIENT")
        .as_deref()
        .and_then(Kind::parse)
        .filter(|kind| matches!(kind, Kind::Raycast | Kind::Desktop));
    let (kind, client, client_version, session) = match (surface, client) {
        (Surface::Mcp, Some((name, version))) => (
            Kind::Mcp,
            Some(name),
            Some(version),
            caller_session_from_environment(),
        ),
        (Surface::Mcp, None) => (Kind::Mcp, None, None, caller_session_from_environment()),
        (Surface::Dashboard, _) => (named.unwrap_or(Kind::Dashboard), None, None, None),
        (Surface::Cli, _) => (
            named.unwrap_or(Kind::Cli),
            client_from_environment(),
            None,
            caller_session_from_environment(),
        ),
    };
    // A plugin hook reads for the agent unasked, whichever way it calls.
    let kind = if client.as_deref().is_some_and(Kind::hook_name) {
        Kind::Hook
    } else {
        kind
    };
    crate::shared::client::caller::set(Caller {
        kind: Some(kind),
        client,
        client_version,
        session,
        call_id: None,
    });
}

/// Credentials never reach the log, even inside arguments: recognizable keys
/// and tokens are masked as everywhere else Mash shows text, and join strings
/// and admin keys, which carry a shared server credential, are replaced.
fn scrub(call: &mut Call) {
    // A successful `forget` names what it removed; its own row must not.
    if let Some(forgotten) = call
        .details
        .as_mut()
        .and_then(|details| details.forgotten.take())
    {
        unname(&mut call.arguments, &forgotten);
    }
    scrub_value(&mut call.arguments);
    if let Some(message) = &mut call.error_message {
        *message = scrub_text(message);
    }
}

fn unname(value: &mut serde_json::Value, forgotten: &str) {
    match value {
        serde_json::Value::String(text) if text == forgotten => "[FORGOTTEN]".clone_into(text),
        serde_json::Value::Array(items) => {
            for item in items {
                unname(item, forgotten);
            }
        }
        serde_json::Value::Object(fields) => {
            for field in fields.values_mut() {
                unname(field, forgotten);
            }
        }
        _ => {}
    }
}

fn scrub_value(value: &mut serde_json::Value) {
    match value {
        serde_json::Value::String(text) => *text = scrub_text(text),
        serde_json::Value::Array(items) => items.iter_mut().for_each(scrub_value),
        serde_json::Value::Object(fields) => fields.values_mut().for_each(scrub_value),
        _ => {}
    }
}

fn scrub_text(text: &str) -> String {
    const SHARED_CREDENTIALS: [&str; 2] = ["mash-join.", "mash-admin."];
    let masked = crate::redaction::Policy::default().text(text);
    masked
        .split_inclusive(char::is_whitespace)
        .map(|word| {
            let start = word
                .find(SHARED_CREDENTIALS[0])
                .or_else(|| word.find(SHARED_CREDENTIALS[1]));
            match start {
                Some(start) => {
                    let end = word.trim_end().len();
                    format!("{}[REDACTED]{}", &word[..start], &word[end..])
                }
                None => word.to_owned(),
            }
        })
        .collect()
}

#[cfg(test)]
mod link_tests;
#[cfg(test)]
mod location_tests;
#[cfg(test)]
mod retention_tests;
#[cfg(test)]
mod tests;
