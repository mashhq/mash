//! Mash's entry in Cursor's `~/.cursor/mcp.json`.
//!
//! Cursor's CLI has no command that registers an MCP server, so this is the
//! one agent settings file Mash edits, and only its own `mcpServers.mash`
//! entry. Every other member is kept as the text it was read as, in the
//! order it was written. A file that is not a JSON object, or whose
//! `mcpServers` is not one, is never written: it may be mid-edit by hand.
use std::ffi::OsString;
use std::path::Path;

use serde::Serialize;
use serde_json::value::RawValue;

const SERVERS: &str = "mcpServers";
const NAME: &str = "mash";
const MALFORMED: &str =
    "is not a JSON object with an object under \"mcpServers\", so Mash left it as it is";

/// A JSON object's members in the order written, each value as its text.
struct Members(Vec<(String, Box<RawValue>)>);

impl<'de> serde::Deserialize<'de> for Members {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct Visitor;
        impl<'de> serde::de::Visitor<'de> for Visitor {
            type Value = Members;

            fn expecting(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                formatter.write_str("a JSON object")
            }

            fn visit_map<A: serde::de::MapAccess<'de>>(
                self,
                mut map: A,
            ) -> Result<Members, A::Error> {
                let mut members = Vec::new();
                while let Some(member) = map.next_entry::<String, Box<RawValue>>()? {
                    members.push(member);
                }
                Ok(Members(members))
            }
        }
        deserializer.deserialize_map(Visitor)
    }
}

/// The stdio server Cursor starts: this executable with `mcp` last.
#[derive(Serialize)]
struct Entry<'a> {
    r#type: &'static str,
    command: &'a str,
    args: Vec<&'a str>,
}

/// An object of `members` (key, value text), its closing brace indented by
/// `indent` spaces.
fn object(members: &[(String, String)], indent: usize) -> String {
    if members.is_empty() {
        return "{}".to_owned();
    }
    let lines: Vec<String> = members
        .iter()
        .map(|(key, value)| {
            let key = serde_json::Value::String(key.clone());
            format!("{:width$}{key}: {value}", "", width = indent + 2)
        })
        .collect();
    format!("{{\n{}\n{:indent$}}}", lines.join(",\n"), "")
}

/// The file's top-level members and those of its `mcpServers`, as text.
type Document = (Vec<(String, String)>, Vec<(String, String)>);

fn parse(text: &str) -> Option<Document> {
    let text_of = |members: Members| -> Vec<(String, String)> {
        members
            .0
            .into_iter()
            .map(|(key, value)| (key, value.get().to_owned()))
            .collect()
    };
    let top = text_of(serde_json::from_str(text).ok()?);
    // A repeated key is read as its last value.
    let servers = match top.iter().rev().find(|(key, _)| key == SERVERS) {
        Some((_, value)) => text_of(serde_json::from_str(value).ok()?),
        None => Vec::new(),
    };
    Some((top, servers))
}

fn render(mut top: Vec<(String, String)>, servers: &[(String, String)]) -> String {
    let servers = object(servers, 2);
    match top.iter().rposition(|(key, _)| key == SERVERS) {
        Some(index) => top[index].1 = servers,
        None => top.push((SERVERS.to_owned(), servers)),
    }
    format!("{}\n", object(&top, 0))
}

/// `text` (the file, or nothing when there is none) with `command` as the
/// `mash` server, where an earlier `mash` entry was.
fn with_server(text: Option<&str>, command: &[&str]) -> Option<String> {
    let (top, mut servers) = match text {
        Some(text) => parse(text)?,
        None => (Vec::new(), Vec::new()),
    };
    let (program, arguments) = command.split_first()?;
    let entry = serde_json::to_string_pretty(&Entry {
        r#type: "stdio",
        command: program,
        args: arguments.to_vec(),
    })
    .ok()?
    .replace('\n', "\n    ");
    match servers.iter().position(|(key, _)| key == NAME) {
        Some(index) => {
            servers[index].1 = entry;
            let mut seen = false;
            servers.retain(|(key, _)| key != NAME || !std::mem::replace(&mut seen, true));
        }
        None => servers.push((NAME.to_owned(), entry)),
    }
    Some(render(top, &servers))
}

/// `text` without the `mash` server: `Ok(None)` when it has none, and
/// `Err` when the file is not one Mash edits.
fn without_server(text: &str) -> Result<Option<String>, ()> {
    let (top, mut servers) = parse(text).ok_or(())?;
    let before = servers.len();
    servers.retain(|(key, _)| key != NAME);
    Ok((servers.len() != before).then(|| render(top, &servers)))
}

fn read(path: &Path) -> Result<Option<String>, String> {
    match std::fs::read_to_string(path) {
        Ok(text) => Ok(Some(text)),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(format!("cannot read {}: {error}", path.display())),
    }
}

/// Replace the file in one rename, private to the user. A file that is a
/// link (from a dotfiles folder, say) stays one: what it names is replaced.
fn replace(path: &Path, text: &str) -> Result<(), String> {
    let target = std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
    let mut partial = target.clone().into_os_string();
    partial.push(".mash-partial");
    let partial = std::path::PathBuf::from(partial);
    crate::platform::write_private(&partial, text, 0o600)
        .and_then(|()| std::fs::rename(&partial, &target))
        .map_err(|error| {
            let _ = std::fs::remove_file(&partial);
            format!("cannot write {}: {error}", path.display())
        })
}

/// Make `command` the `mash` server in the file at `path`, creating it.
pub(in crate::core) fn register(path: &Path, command: &[OsString]) -> Result<(), String> {
    let command: Vec<&str> = command
        .iter()
        .map(|part| part.to_str())
        .collect::<Option<_>>()
        .ok_or("the path of this Mash executable is not valid Unicode")?;
    let current = read(path)?;
    let updated = with_server(current.as_deref(), &command).ok_or_else(|| {
        format!(
            "{} {MALFORMED}; repair the file and rerun `mash init`",
            path.display()
        )
    })?;
    replace(path, &updated)
}

/// Take the `mash` server out of the file at `path`, leaving everything
/// else, an emptied `mcpServers` included. Says whether there was one.
pub(in crate::core) fn unregister(path: &Path) -> Result<bool, String> {
    let Some(current) = read(path)? else {
        return Ok(false);
    };
    match without_server(&current) {
        Ok(Some(updated)) => replace(path, &updated).map(|()| true),
        Ok(None) => Ok(false),
        Err(()) => Err(format!(
            "{} {MALFORMED}; delete its \"mash\" entry by hand",
            path.display()
        )),
    }
}

#[cfg(test)]
mod tests;
