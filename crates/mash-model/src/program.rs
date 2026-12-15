//! The program a recorded shell command ran, read literally, and the exit
//! status its result recorded.
//!
//! A shell call is named by the first word of its command once the wrappers
//! that only prepare a run are taken away: `cd DIR &&`, `export`, `source`,
//! `set`, `NAME=value`, `env`, `timeout N`, `sudo`, `nice`, `nohup`, `time`,
//! `exec`, `command`, `agent-test`, and a `bash -c` or `sh -lc` script,
//! which is read in its turn. The name is the word's last path segment.
//! A command the shell reader cannot read literally (a loop, a condition, a
//! group, or an expansion where the program should be) is unclassified,
//! never guessed. Only the name is kept, never the command.
use crate::references::shell::{self, Item};
use crate::tools::ToolCall;
use serde::Deserialize;
use serde_json::Value;

#[cfg(test)]
mod tests;

/// What a shell call ran.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Program {
    Named(String),
    /// The command could not be read literally.
    Unclassified,
}

impl Program {
    /// The stored form of whether a name was read.
    pub const fn status(&self) -> &'static str {
        match self {
            Self::Named(_) => "named",
            Self::Unclassified => "unclassified",
        }
    }

    pub fn name(&self) -> Option<&str> {
        match self {
            Self::Named(name) => Some(name),
            Self::Unclassified => None,
        }
    }
}

/// Tool names whose arguments hold a command line run by a shell.
const SHELL_TOOLS: [&str; 7] = [
    "Bash",
    "bash",
    "shell",
    "exec_command",
    "commandExecution",
    "shell_command",
    "mcp__terminal__run_in_terminal",
];

/// Wrapper scripts are read at most this deep.
const DEPTH: usize = 4;

/// The longest program name kept.
const MAX_NAME: usize = 128;

#[derive(Deserialize)]
struct Arguments {
    #[serde(alias = "cmd")]
    command: Option<Command>,
}

/// A command line, or the argument vector Codex records.
#[derive(Deserialize)]
#[serde(untagged)]
enum Command {
    Line(String),
    Vector(Vec<String>),
}

/// The program a shell call ran; `None` when the call is not a shell call
/// or records no command.
pub fn of(call: &ToolCall) -> Option<Program> {
    let name = call.name.as_deref()?;
    if !SHELL_TOOLS.contains(&name.strip_prefix("functions.").unwrap_or(name)) {
        return None;
    }
    let input = call.input.as_ref()?;
    let arguments: Arguments = match input {
        Value::String(text) => serde_json::from_str(text).ok()?,
        _ => serde_json::from_value(input.clone()).ok()?,
    };
    Some(match arguments.command? {
        Command::Line(line) => line_program(&line, 0),
        Command::Vector(words) => {
            words_program(words.into_iter().map(Some).collect(), 0).unwrap_or(Program::Unclassified)
        }
    })
}

/// The program of a whole command line: that of its first command that runs
/// one.
fn line_program(line: &str, depth: usize) -> Program {
    let Some(items) = shell::parse(line) else {
        return Program::Unclassified;
    };
    for item in items {
        if let Item::Command(simple) = item
            && let Some(program) = words_program(simple.words, depth)
        {
            return program;
        }
    }
    Program::Unclassified
}

/// The program one simple command runs, or `None` when it only prepares the
/// shell (`cd`, `export`, `set`) and the next command decides.
fn words_program(mut words: Vec<Option<String>>, depth: usize) -> Option<Program> {
    // Leading NAME=value assignments only set the command's environment.
    let start = words
        .iter()
        .position(|word| !word.as_deref().is_some_and(assignment))
        .unwrap_or(words.len());
    words.drain(..start);
    let first = words.first()?;
    let Some(first) = first.as_deref() else {
        return Some(Program::Unclassified);
    };
    let base = basename(first);
    match base {
        "cd" | "pushd" | "popd" | "export" | "source" | "." | "set" | "unset" | "shopt"
        | "ulimit" | "umask" | "true" | ":" | "trap" => None,
        "env" => {
            let rest = skip_options(&words[1..], |_| false);
            words_program(rest.to_vec(), depth)
        }
        "sudo" | "nice" | "nohup" | "time" | "exec" | "command" | "builtin" | "agent-test"
        | "stdbuf" | "ionice" | "chrt" => {
            let rest = skip_options(&words[1..], |word| word.bytes().all(|b| b.is_ascii_digit()));
            words_program(rest.to_vec(), depth)
        }
        "timeout" => {
            let rest = skip_options(&words[1..], |_| false);
            // The duration comes before the program.
            words_program(rest.get(1..).unwrap_or_default().to_vec(), depth)
        }
        "bash" | "sh" | "zsh" | "dash" => match script(&words[1..]) {
            Some(Some(script)) if depth < DEPTH => Some(line_program(script, depth + 1)),
            Some(_) => Some(Program::Unclassified),
            None => Some(named(base)),
        },
        _ => Some(named(base)),
    }
}

/// The words after a wrapper's own options, and after any word `argument`
/// takes as one of their values.
fn skip_options(words: &[Option<String>], argument: impl Fn(&str) -> bool) -> &[Option<String>] {
    let skipped = words
        .iter()
        .take_while(|word| {
            word.as_deref()
                .is_some_and(|word| word.starts_with('-') || argument(word))
        })
        .count();
    &words[skipped..]
}

/// The script of `bash -c SCRIPT` (or `-lc`, `-ec`): `None` when the shell
/// is given no `-c`, `Some(None)` when the script is not literal.
#[expect(clippy::option_option, reason = "no script versus an unreadable one")]
fn script(words: &[Option<String>]) -> Option<Option<&str>> {
    let mut words = words.iter();
    while let Some(word) = words.next() {
        let word = word.as_deref()?;
        if !word.starts_with('-') || word.starts_with("--") {
            return None;
        }
        if word.contains('c') {
            return Some(words.next().and_then(|script| script.as_deref()));
        }
    }
    None
}

fn named(base: &str) -> Program {
    let readable = !base.is_empty()
        && base.len() <= MAX_NAME
        && !base.starts_with('-')
        && !base.starts_with(|c: char| c.is_ascii_digit())
        && !base.contains(|c: char| c.is_control() || c.is_whitespace() || c == '=')
        // A name holding a credential or private span is not kept.
        && crate::redaction::Policy::ON.text(base) == base
        && crate::redaction::private(base) == base;
    if readable {
        Program::Named(base.to_owned())
    } else {
        Program::Unclassified
    }
}

fn basename(word: &str) -> &str {
    word.rsplit('/').next().unwrap_or(word)
}

fn assignment(word: &str) -> bool {
    word.split_once('=').is_some_and(|(name, _)| {
        !name.is_empty()
            && name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
            && !name.as_bytes()[0].is_ascii_digit()
    })
}

/// The exit status a tool's recorded result or item states: Codex's
/// `exitCode` on a command item, or `metadata.exit_code` on a function
/// output. Other shapes, including free text, record none.
pub fn exit_status(content: &str) -> Option<i64> {
    #[derive(Deserialize)]
    struct Recorded {
        #[serde(rename = "exitCode")]
        exit_code: Option<i64>,
        metadata: Option<Metadata>,
    }
    #[derive(Deserialize)]
    struct Metadata {
        exit_code: Option<i64>,
    }
    // Most bodies are not such items: look for the key before parsing.
    if !content.trim_start().starts_with('{')
        || !(content.contains("\"exitCode\"") || content.contains("\"exit_code\""))
    {
        return None;
    }
    let recorded: Recorded = serde_json::from_str(content).ok()?;
    recorded
        .exit_code
        .or_else(|| recorded.metadata.and_then(|metadata| metadata.exit_code))
        .filter(|code| (-(1 << 31)..(1 << 31)).contains(code))
}
