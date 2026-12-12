//! Provider argument schemas; shell reads are deliberately not inferred.
use super::{Kind, Relation, dialogue, extract::Sink};
use crate::tools::ToolCall;
use regex::Regex;
use serde::Deserialize;
use serde_json::Value;
use std::borrow::Cow;
use std::sync::LazyLock;

#[derive(Default, Deserialize)]
struct Arguments {
    file_path: Option<String>,
    notebook_path: Option<String>,
    #[serde(alias = "filePath", alias = "TargetFile")]
    path: Option<String>,
    #[serde(alias = "cmd")]
    command: Option<String>,
    #[serde(alias = "cwd")]
    workdir: Option<String>,
    patch: Option<String>,
    #[serde(default)]
    changes: Vec<Change>,
}

#[derive(Deserialize)]
struct Change {
    path: String,
}

fn input(call: &ToolCall) -> Option<Cow<'_, Value>> {
    let input = call.input.as_ref()?;
    Some(match input {
        Value::String(text) => serde_json::from_str(text).map_or(Cow::Borrowed(input), Cow::Owned),
        _ => Cow::Borrowed(input),
    })
}

pub(super) fn call(call: &ToolCall, sink: &mut Sink<'_>) {
    let Some(name) = call.name.as_deref() else {
        return;
    };
    let name = name.strip_prefix("functions.").unwrap_or(name);
    let Some(input) = input(call) else {
        return;
    };
    if name == "apply_patch"
        && let Some(patch) = input.as_str()
    {
        patch_paths(patch, sink);
        return;
    }
    let Ok(args) = serde_json::from_value::<Arguments>(input.into_owned()) else {
        return;
    };
    let relation = match (sink.chat.provider, name) {
        (
            crate::provider::Provider::ClaudeCode,
            "Edit" | "Write" | "MultiEdit" | "NotebookEdit",
        )
        | (crate::provider::Provider::Opencode, "edit" | "write")
        | (crate::provider::Provider::Copilot, "edit" | "create")
        | (crate::provider::Provider::Cursor, "edit_file" | "write")
        | (
            crate::provider::Provider::Antigravity,
            "write_to_file" | "replace_file_content" | "multi_replace_file_content",
        ) => Some(Relation::Edited),
        (crate::provider::Provider::ClaudeCode, "Read")
        | (crate::provider::Provider::Opencode, "read")
        | (crate::provider::Provider::Copilot, "view" | "read_file")
        | (crate::provider::Provider::Cursor, "read_file")
        | (crate::provider::Provider::Antigravity, "view_file") => Some(Relation::Read),
        _ => None,
    };
    if let Some(relation) = relation
        && let Some(path) = args.file_path.or(args.notebook_path).or(args.path)
    {
        sink.file(&path, args.workdir.as_deref(), relation);
    }
    if name == "apply_patch"
        && let Some(patch) = args.patch
    {
        patch_paths(&patch, sink);
    }
    if name == "fileChange" {
        for change in args.changes {
            sink.file(&change.path, args.workdir.as_deref(), Relation::Edited);
        }
    }
}

fn patch_paths(patch: &str, sink: &mut Sink<'_>) {
    if !patch.starts_with("*** Begin Patch\n") {
        return;
    }
    for line in patch.lines() {
        for prefix in [
            "*** Add File: ",
            "*** Update File: ",
            "*** Delete File: ",
            "*** Move to: ",
        ] {
            if let Some(path) = line.strip_prefix(prefix) {
                sink.file(path, None, Relation::Edited);
            }
        }
    }
}

static COMMIT_RESULT: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?m)^\[[^\]\r\n]+ ([0-9a-fA-F]{7,40})\] [^\r\n]+$").expect("constant regex")
});

/// Split only outside shell quotes. This recognizes simple command lists,
/// never source text quoted to echo, Python, a shell, or another interpreter.
fn commands(text: &str) -> Vec<&str> {
    let mut quote = None;
    let mut escaped = false;
    let mut start = 0;
    let mut parts = Vec::new();
    for (at, ch) in text.char_indices() {
        if escaped {
            escaped = false;
            continue;
        }
        if ch == '\\' && quote != Some('\'') {
            escaped = true;
            continue;
        }
        if quote == Some(ch) {
            quote = None;
            continue;
        }
        if quote.is_none() {
            if matches!(ch, '\'' | '"') {
                quote = Some(ch);
            } else if matches!(ch, ';' | '&' | '\n') {
                parts.push(text[start..at].trim());
                start = at + ch.len_utf8();
            }
        }
    }
    if quote.is_some() || escaped {
        return Vec::new();
    }
    parts.push(text[start..].trim());
    parts
}

fn made(command: &str, output: &str, cwd: Option<&str>, sink: &mut Sink<'_>) {
    // No substitutions, pipes, subshells, redirected script input or changes
    // of working directory: the result must belong to this recorded checkout.
    if command.contains(['`', '$', '|', '(', ')', '<', '>'])
        || command
            .split_whitespace()
            .any(|word| matches!(word, "cd" | "-C" | "--git-dir" | "--work-tree"))
    {
        return;
    }
    for command in commands(command) {
        let words: Vec<_> = command.split_whitespace().take(3).collect();
        match words.as_slice() {
            ["git", "commit", ..] => {
                if super::files::path(sink.chat, "reference-check", cwd).is_none() {
                    continue;
                }
                for found in COMMIT_RESULT.captures_iter(output) {
                    sink.local(Kind::Commit, &found[1].to_ascii_lowercase(), Relation::Made);
                }
            }
            ["gh", "pr", "create"] => printed_urls(output, Kind::PullRequest, sink),
            ["gh", "issue", "create"] => printed_urls(output, Kind::Issue, sink),
            _ => {}
        }
    }
}

fn printed_urls(output: &str, kind: Kind, sink: &mut Sink<'_>) {
    for line in output.lines() {
        let line = line.trim();
        if dialogue::github(line).is_some() {
            dialogue::urls(line, Relation::Made, Some(kind), sink);
        }
    }
}

#[derive(Deserialize)]
#[serde(untagged)]
enum Output {
    Envelope { output: String },
    Blocks(Vec<TextBlock>),
}

#[derive(Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
enum TextBlock {
    Text {
        text: String,
    },
    InputText {
        text: String,
    },
    #[serde(other)]
    Other,
}

pub(super) fn result(call: &ToolCall, content: &str, sink: &mut Sink<'_>) {
    let name = call
        .name
        .as_deref()
        .unwrap_or_default()
        .trim_start_matches("functions.");
    if !matches!(
        name,
        "Bash" | "bash" | "exec_command" | "commandExecution" | "shell_command"
    ) {
        return;
    }
    let Some(input) = input(call) else {
        return;
    };
    let Ok(args) = serde_json::from_value::<Arguments>(input.into_owned()) else {
        return;
    };
    let Some(command) = args.command else {
        return;
    };
    match serde_json::from_str::<Output>(content) {
        Ok(Output::Envelope { output }) => made(&command, &output, args.workdir.as_deref(), sink),
        Ok(Output::Blocks(blocks)) => {
            for block in blocks {
                if let TextBlock::Text { text } | TextBlock::InputText { text } = block {
                    made(&command, &text, args.workdir.as_deref(), sink);
                }
            }
        }
        Err(_) => made(&command, content, args.workdir.as_deref(), sink),
    }
}

#[derive(Deserialize)]
#[serde(tag = "type", rename_all = "camelCase")]
enum Codex {
    CommandExecution {
        command: String,
        cwd: Option<String>,
        #[serde(rename = "aggregatedOutput")]
        aggregated_output: Option<String>,
        #[serde(rename = "exitCode")]
        exit_code: Option<i64>,
    },
    FileChange {
        changes: Vec<Change>,
    },
}

pub(super) fn codex(content: &str, sink: &mut Sink<'_>) {
    match serde_json::from_str::<Codex>(content) {
        Ok(Codex::CommandExecution {
            command,
            cwd,
            aggregated_output: Some(output),
            exit_code: Some(0),
        }) => made(&command, &output, cwd.as_deref(), sink),
        Ok(Codex::FileChange { changes }) => {
            for change in changes {
                sink.file(&change.path, None, Relation::Edited);
            }
        }
        _ => {}
    }
}
