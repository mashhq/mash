//! Provider argument schemas; shell reads are deliberately not inferred.
use super::{Chat, Relation, command, dialogue, extract::Sink};
use crate::{provider::Provider, tools::ToolCall};
use serde::Deserialize;
use serde_json::Value;
use std::borrow::Cow;
use std::collections::HashMap;

#[derive(Default, Deserialize)]
struct Arguments {
    file_path: Option<String>,
    notebook_path: Option<String>,
    #[serde(alias = "filePath", alias = "TargetFile")]
    path: Option<String>,
    #[serde(alias = "cmd")]
    command: Option<Command>,
    #[serde(alias = "cwd")]
    workdir: Option<String>,
    patch: Option<String>,
    url: Option<String>,
    #[serde(default)]
    changes: Vec<Change>,
}

/// A command line, or the argument vector older Codex sessions recorded.
#[derive(Deserialize)]
#[serde(untagged)]
enum Command {
    Line(String),
    Vector(Vec<String>),
}

impl Command {
    fn line(self) -> String {
        match self {
            Self::Line(line) => line,
            Self::Vector(words) => words
                .iter()
                .map(|word| format!("'{}'", word.replace('\'', r"'\''")))
                .collect::<Vec<_>>()
                .join(" "),
        }
    }
}

#[derive(Deserialize)]
struct Change {
    path: String,
}

const SHELLS: [&str; 6] = [
    "Bash",
    "bash",
    "shell",
    "exec_command",
    "commandExecution",
    "shell_command",
];

fn input(call: &ToolCall) -> Option<Cow<'_, Value>> {
    let input = call.input.as_ref()?;
    Some(match input {
        Value::String(text) => serde_json::from_str(text).map_or(Cow::Borrowed(input), Cow::Owned),
        _ => Cow::Borrowed(input),
    })
}

fn name(call: &ToolCall) -> &str {
    let name = call.name.as_deref().unwrap_or_default();
    name.strip_prefix("functions.").unwrap_or(name)
}

fn arguments(call: &ToolCall) -> Option<Arguments> {
    serde_json::from_value(input(call)?.into_owned()).ok()
}

/// The working directory of each shell call. Claude Code's shell keeps a
/// `cd` for later calls; Codex starts each command in its stated folder.
pub(super) struct Shell {
    keeps: bool,
    home: Option<String>,
    current: Option<String>,
    at: HashMap<String, Option<String>>,
}

impl Shell {
    pub fn new(chat: &Chat<'_>) -> Self {
        Self {
            keeps: chat.provider != Provider::Codex,
            home: chat.folder.and_then(crate::project::folder),
            current: chat.folder.and_then(crate::project::folder),
            at: HashMap::new(),
        }
    }

    /// Where a call ran: its stated folder, else the shell's at that call.
    pub fn at(&self, call: &ToolCall) -> Option<String> {
        if let Some(workdir) = arguments(call).and_then(|a| a.workdir) {
            return crate::project::folder(&workdir);
        }
        match call.call_id.as_deref().and_then(|id| self.at.get(id)) {
            Some(at) => at.clone(),
            None if self.keeps => None,
            None => self.current.clone(),
        }
    }

    fn enter(&mut self, call: &ToolCall, command: &str, workdir: Option<&str>) -> Option<String> {
        let here = match workdir {
            Some(workdir) => crate::project::folder(workdir),
            None => self.current.clone(),
        };
        if let Some(id) = &call.call_id {
            self.at.insert(id.clone(), here.clone());
        }
        if self.keeps && workdir.is_none() {
            // An unreadable command may have moved the shell anywhere. Claude
            // Code moves a shell that left the project back into it, so only
            // a folder inside the project is known to have been kept.
            let after = command::walk(command, here.as_deref()).and_then(|walk| walk.after);
            self.current = after.filter(|after| {
                self.home.as_deref().is_some_and(|home| {
                    after == home || after.starts_with(&format!("{}/", home.trim_end_matches('/')))
                })
            });
        }
        here
    }
}

pub(super) fn call(call: &ToolCall, shell: &mut Shell, sink: &mut Sink<'_>) {
    let name = name(call);
    let Some(input) = input(call) else {
        return;
    };
    if name == "apply_patch"
        && let Some(patch) = input.as_str()
    {
        patch_paths(patch, None, sink);
        return;
    }
    let Ok(args) = serde_json::from_value::<Arguments>(input.into_owned()) else {
        return;
    };
    let relation = match (sink.chat.provider, name) {
        (Provider::ClaudeCode, "Edit" | "Write" | "MultiEdit" | "NotebookEdit")
        | (Provider::Opencode, "edit" | "write")
        | (Provider::Copilot, "edit" | "create")
        | (Provider::Cursor, "edit_file" | "write")
        | (
            Provider::Antigravity,
            "write_to_file" | "replace_file_content" | "multi_replace_file_content",
        ) => Some(Relation::Edited),
        (Provider::ClaudeCode, "Read")
        | (Provider::Opencode, "read")
        | (Provider::Copilot, "view" | "read_file")
        | (Provider::Cursor, "read_file")
        | (Provider::Antigravity, "view_file") => Some(Relation::Read),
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
        patch_paths(&patch, args.workdir.as_deref(), sink);
    }
    if name == "fileChange" {
        for change in args.changes {
            sink.file(&change.path, args.workdir.as_deref(), Relation::Edited);
        }
    }
    if matches!(name, "WebFetch" | "web_fetch" | "fetch")
        && let Some(url) = args.url
    {
        dialogue::urls(&url, Relation::Mentioned, None, sink);
    }
    if SHELLS.contains(&name)
        && let Some(command) = args.command
    {
        let command = command.line();
        let here = shell.enter(call, &command, args.workdir.as_deref());
        named(&command, here.as_deref(), sink);
    }
}

/// What a command names in its own text: GitHub addresses and `gh` items.
fn named(command: &str, here: Option<&str>, sink: &mut Sink<'_>) {
    dialogue::urls(command, Relation::Mentioned, None, sink);
    if let Some(walk) = command::walk(command, here) {
        walk.mentions(sink);
    }
}

fn patch_paths(patch: &str, workdir: Option<&str>, sink: &mut Sink<'_>) {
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
                sink.file(path, workdir, Relation::Edited);
            }
        }
    }
}

#[derive(Deserialize)]
#[serde(untagged)]
enum Output {
    Envelope {
        output: String,
        metadata: Option<Metadata>,
    },
    Blocks(Vec<TextBlock>),
}

#[derive(Deserialize)]
struct Metadata {
    exit_code: Option<i64>,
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

pub(super) fn result(call: &ToolCall, cwd: Option<&str>, content: &str, sink: &mut Sink<'_>) {
    if !SHELLS.contains(&name(call)) {
        return;
    }
    let Some(command) = arguments(call).and_then(|args| args.command) else {
        return;
    };
    let command = command.line();
    let outputs: Vec<Cow<'_, str>> = match serde_json::from_str::<Output>(content) {
        Ok(Output::Envelope { output, metadata }) => {
            if metadata
                .and_then(|m| m.exit_code)
                .is_some_and(|code| code != 0)
            {
                return;
            }
            vec![Cow::Owned(output)]
        }
        Ok(Output::Blocks(blocks)) => blocks
            .into_iter()
            .filter_map(|block| match block {
                TextBlock::Text { text } | TextBlock::InputText { text } => Some(Cow::Owned(text)),
                TextBlock::Other => None,
            })
            .collect(),
        Err(_) => vec![Cow::Borrowed(content)],
    };
    let walk = command::walk(&command, cwd);
    for output in outputs {
        command::output(&command, walk.as_ref(), &output, sink);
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
            aggregated_output,
            exit_code,
        }) => {
            named(&command, cwd.as_deref(), sink);
            if let (Some(output), Some(0)) = (aggregated_output, exit_code) {
                let walk = command::walk(&command, cwd.as_deref());
                command::output(&command, walk.as_ref(), &output, sink);
            }
        }
        Ok(Codex::FileChange { changes }) => {
            for change in changes {
                sink.file(&change.path, None, Relation::Edited);
            }
        }
        _ => {}
    }
}
