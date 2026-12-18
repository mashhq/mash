//! The `mash` and `mash-server` executables: argument parsing and output over
//! the typed application library, `mash-app`.
// The search futures this crate drives nest deeper than the default limit
// when the compiler proves them `Send`, as they do in `mash-app`.
#![recursion_limit = "256"]
mod cli;

use std::ffi::OsString;
use std::io::{self, IsTerminal, Write};

use mash_app::{
    BROKEN_PIPE, blocking, chat_catalog, config, core, observability, records, remote, runtime,
    search_filter, search_results, semantic, shared, usage, views, watch, write_json,
};
use mash_dash as dash;
use mash_mcp as mcp;
use mash_model::{AppError, platform, provider, redaction, role};
use serde::Serialize;

/// Build-time generation of the bundled history skill from the live MCP contract.
pub use mash_mcp::guidance::{generate_history_skill, validate_history_release};

fn mash_description() -> &'static str {
    if dash::has_web_dashboard() {
        "Search saved coding-agent chats. Open the browser dashboard with mash dash, \
         or connect an agent with mash init."
    } else {
        "Search saved coding-agent chats from the terminal with mash search, \
         or connect an agent with mash init."
    }
}

/// Runs mash with the process arguments, writing JSON or serving stdio MCP.
///
/// `revision` is the commit the program was built from. The programs' own
/// package compiles it in and hands it over here, so that a new commit
/// compiles those few lines again and not this crate.
///
/// # Examples
///
/// ```no_run
/// let exit_code = mash_cli::main_entry("unknown");
/// std::process::exit(exit_code);
/// ```
#[must_use]
pub fn main_entry(revision: &'static str) -> i32 {
    mash_app::set_build_revision(revision);
    // This is the program the person runs: its calls go in their usage log.
    usage::claim_home_log();
    observability::initialize();
    if let Some(code) = semantic::remote_reranker::managed::entry(std::env::args_os()) {
        return code;
    }
    #[cfg(unix)]
    if let Some(code) = mash_app::core::host::native::entry(std::env::args_os()) {
        return code;
    }
    let mut stdout = io::stdout();
    let terminal = stdout.is_terminal();
    let arguments = std::env::args_os().collect::<Vec<_>>();
    execute(
        mcp::front::back_end_arguments(arguments.clone()).unwrap_or(arguments),
        &mut stdout,
        &mut io::stderr(),
        terminal,
    )
}

fn execute<I, T>(args: I, stdout: &mut dyn Write, stderr: &mut dyn Write, terminal: bool) -> i32
where
    I: IntoIterator<Item = T>,
    T: Into<OsString> + Clone,
{
    let arguments: Vec<OsString> = args.into_iter().map(Into::into).collect();
    // A person at a terminal reads text; `--json`, a pipe or a script gets JSON.
    let terminal = terminal && !cli::asks_for_json(&arguments);
    let recording = cli::usage::start(&arguments);
    usage::name_caller(usage::Surface::Cli, None);
    let trace = usage::Trace::default();
    let result = trace.sync_scope(|| cli::run(arguments.clone()));
    let mut counted = Counted {
        inner: stdout,
        bytes: 0,
        kept: Vec::new(),
    };
    let code = respond(
        result_ref(&result),
        &mut counted,
        stderr,
        terminal,
        &arguments,
    );
    if let Some(recording) = recording {
        let printed = String::from_utf8(counted.kept).ok();
        recording.finish(&result, Some(counted.bytes), printed, &trace);
    }
    // Let queued writes finish before process exit, including SQLite's
    // two-second lock wait and first-use schema creation. Recording remains
    // best effort: a stalled or failed writer must not fail the command.
    usage::flush(std::time::Duration::from_secs(5));
    code
}

/// Counts the bytes a command prints, and keeps up to [`KEPT`] of them, so
/// the usage log can note what the command returned.
struct Counted<'a> {
    inner: &'a mut dyn Write,
    bytes: u64,
    kept: Vec<u8>,
}

/// The most printed output kept for the usage log's references.
const KEPT: usize = 16 * 1024 * 1024;

impl Write for Counted<'_> {
    fn write(&mut self, buffer: &[u8]) -> io::Result<usize> {
        let written = self.inner.write(buffer)?;
        self.bytes += u64::try_from(written).unwrap_or(0);
        if self.kept.len() + written <= KEPT {
            self.kept.extend_from_slice(&buffer[..written]);
        }
        Ok(written)
    }
    fn flush(&mut self) -> io::Result<()> {
        self.inner.flush()
    }
}

fn result_ref(result: &Result<cli::Response, AppError>) -> Result<&cli::Response, &AppError> {
    result.as_ref()
}

fn respond(
    result: Result<&cli::Response, &AppError>,
    stdout: &mut dyn Write,
    stderr: &mut dyn Write,
    terminal: bool,
    arguments: &[OsString],
) -> i32 {
    match result {
        // MCP owns stdout for its entire session, including shutdown.
        // A stream has already printed every update, one line each.
        Ok(cli::Response::ServerStopped | cli::Response::Streamed { .. }) => 0,
        // The async runtime and its lease are gone; start the replacement.
        Ok(cli::Response::WatchReplaced { reason, executable }) => {
            let _ = write_json(stderr, &reason);
            if cfg!(unix) {
                let _ = write_json(stderr, &WatchRestart::event());
                let error = runtime::restart(executable, arguments);
                let _ = write_json(stderr, &error);
                error.code
            } else {
                reason.code
            }
        }
        // Help is for a person to read: plain text, as clap renders it.
        Ok(cli::Response::Help { help }) => write_text(stdout, stderr, help),
        Ok(cli::Response::Setup(value)) if terminal => {
            let core::Response::Init(report) = value.as_ref() else {
                let error = AppError::internal("wizard did not return a setup report");
                let _ = write_json(stderr, &error);
                return error.code;
            };
            let summary = report.terminal_summary(dash::has_web_dashboard());
            write_summary(stdout, stderr, value, &summary)
        }
        Ok(cli::Response::InitCancelled { .. }) if terminal => 0,
        Ok(response) => {
            if terminal && let cli::Response::Operation(value) = &response {
                if let core::Response::Uninstall(report) = value.as_ref() {
                    return write_summary(stdout, stderr, value, &report.terminal_summary());
                }
                if let Some(text) = readable(value) {
                    return write_summary(stdout, stderr, value, &text);
                }
            }
            match write_json(stdout, &response) {
                // A reader that stopped early (`mash ... | head`) is not a failure.
                Err(error) if error.code == BROKEN_PIPE => 0,
                Err(error) => {
                    let _ = write_json(stderr, &error);
                    error.code
                }
                Ok(()) => match response {
                    cli::Response::Operation(value) | cli::Response::Setup(value) => {
                        operation_exit(value, Some(stderr))
                    }
                    _ => 0,
                },
            }
        }
        Err(error) if error.code == BROKEN_PIPE => 0,
        // Usage errors already read as clap writes them, help included.
        Err(error) if terminal => {
            let message = error.error.message.trim_end();
            let _ = if error.error.kind == mash_model::ErrorKind::Usage {
                writeln!(stderr, "{message}")
            } else {
                writeln!(stderr, "Error: {message}")
            };
            error.code
        }
        Err(error) => {
            let _ = write_json(stderr, &error);
            error.code
        }
    }
}

/// The text a person at a terminal reads for a command's answer, rendered
/// from the same compact result the MCP tools return. Commands whose answer
/// is data for another program, such as `query` or `status --installation`,
/// keep printing JSON.
fn readable(value: &core::Response) -> Option<String> {
    use core::Response as R;
    let shown = matches!(
        value,
        R::Search(_)
            | R::ListChats(_)
            | R::View(_)
            | R::Status(_)
            | R::Doctor(_)
            | R::Index(_)
            | R::Forget(_)
            | R::ModelsInstall(_)
            | R::ExportHistory(_)
            | R::ImportHistory(_)
            | R::ListAttachments(_)
            | R::Records(_)
    );
    if !shown {
        return None;
    }
    let detail = core::output::Detail::Compact;
    let structured = core::output::serialize(value, detail).ok()?;
    core::output::text::render(value, detail, &structured).ok()
}

fn write_summary(
    stdout: &mut dyn Write,
    stderr: &mut dyn Write,
    value: &core::Response,
    summary: &str,
) -> i32 {
    let written = write_text(stdout, stderr, summary);
    if written == 0 {
        operation_exit(value, None)
    } else {
        written
    }
}

fn operation_exit(value: &core::Response, error_output: Option<&mut dyn Write>) -> i32 {
    if let Some(error) = value.failure() {
        if let Some(output) = error_output {
            let _ = write_json(output, error);
        }
        error.code
    } else if value.needs_retry() {
        9
    } else {
        i32::from(value.reports_problem())
    }
}

/// Logged before a replaced watcher starts its replacement in place.
#[derive(Serialize)]
struct WatchRestart {
    event: &'static str,
    reason: &'static str,
}

impl WatchRestart {
    const fn event() -> Self {
        Self {
            event: "watch-restart",
            reason: "executable-replaced",
        }
    }
}

/// Prints terminal text and returns the exit code. A reader that stopped early
/// (`mash --help | head`) is not a failure.
fn write_text(stdout: &mut dyn Write, stderr: &mut dyn Write, text: &str) -> i32 {
    let text = text.trim_end();
    match writeln!(stdout, "{text}").and_then(|()| stdout.flush()) {
        Ok(()) => 0,
        Err(error) if error.kind() == io::ErrorKind::BrokenPipe => 0,
        Err(error) => {
            let error = AppError::io(error);
            let _ = write_json(stderr, &error);
            error.code
        }
    }
}

#[cfg(test)]
mod output_tests {
    use std::io::{self, Write};

    /// A reader that has gone away, as with `mash ... | head`.
    struct Closed;

    impl Write for Closed {
        fn write(&mut self, _: &[u8]) -> io::Result<usize> {
            Err(io::ErrorKind::BrokenPipe.into())
        }
        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }

    #[test]
    fn a_closed_output_pipe_exits_quietly() {
        let mut stderr = Vec::new();
        let code = super::execute(["mash", "--version"], &mut Closed, &mut stderr, false);
        assert_eq!(code, 0);
        assert!(stderr.is_empty(), "{}", String::from_utf8_lossy(&stderr));
    }
}
