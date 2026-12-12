//! The plugin Mash writes itself, for an agent that has no marketplace Mash
//! is in. The files are built into this binary and written under Mash's own
//! directory (`~/.mash/plugin/<agent>`); the agent's CLI is then told where
//! the folder is, so Mash still never edits the agent's settings (Cursor,
//! below, is the exception).
//!
//! `OpenCode`'s folder holds the hook scripts every agent runs and the
//! skills. It is the one folder no agent is given: `OpenCode` installs a
//! small package from the repository (`plugins/mash/opencode`), which reads
//! the skills and runs the scripts from here. Antigravity's holds a manifest and hook
//! definitions (`plugins/mash/antigravity`), the scripts those hooks run,
//! and the skills; `agy plugin install` copies it into Antigravity's own
//! directory, marker included, so the copy can be judged the same way.
//! Cursor's holds a manifest and hook definitions (`plugins/mash/cursor`)
//! with the scripts and skills. Its CLI installs no plugin, so Mash itself
//! copies the folder into Cursor's local plugins ([`copy`]): the one
//! agent whose own files Mash writes.
//! None of them has a plugin namespace, so each skill is written as
//! `mash-NAME` where Claude Code shows `/mash:NAME`.
use std::path::{Path, PathBuf};

/// The agent a bundle is written for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::core) enum Kind {
    Opencode,
    Antigravity,
    Cursor,
}

impl Kind {
    /// The folder below `~/.mash/plugin`, and the area of `plugins/mash`
    /// holding the files only this agent gets.
    const fn name(self) -> &'static str {
        match self {
            Self::Opencode => "opencode",
            Self::Antigravity => "antigravity",
            Self::Cursor => "cursor",
        }
    }
}

/// One file of `plugins/mash`, built into the binary.
struct Source {
    /// Its path below `plugins/mash`, with forward slashes.
    path: &'static str,
    text: &'static str,
}

macro_rules! source {
    ($path:literal) => {
        Source {
            path: $path,
            text: include_str!(concat!("../../../plugins/mash/", $path)),
        }
    };
}

/// Every file a bundle is made from. A test compares this table with the
/// folders it names, so a new skill or hook script cannot be left out.
const SOURCES: &[Source] = &[
    source!("antigravity/assets/logo.svg"),
    source!("antigravity/hooks.json"),
    source!("antigravity/plugin.json"),
    source!("cursor/hooks.json"),
    source!("cursor/plugin.json"),
    source!("hooks/file_context.py"),
    source!("hooks/prompt_recall.py"),
    source!("hooks/python.sh"),
    source!("hooks/recall_common.py"),
    source!("hooks/record_capture.py"),
    source!("hooks/record_index.py"),
    source!("hooks/record_recall.py"),
    source!("hooks/session_start.py"),
    source!("skills/analyze/SKILL.md"),
    source!("skills/analyze/references/queries.md"),
    source!("skills/brief/SKILL.md"),
    source!("skills/check/SKILL.md"),
    source!("skills/dashboard/SKILL.md"),
    source!("skills/export/SKILL.md"),
    source!("skills/forget/SKILL.md"),
    source!("skills/handoff/SKILL.md"),
    source!("skills/history/SKILL.md"),
    source!("skills/history/contract.json"),
    source!("skills/results/SKILL.md"),
    source!("skills/resume/SKILL.md"),
    source!("skills/review-memory/SKILL.md"),
    source!("skills/save-memory/SKILL.md"),
    source!("skills/setup/SKILL.md"),
    source!("skills/show-memory/SKILL.md"),
    source!("skills/standup/SKILL.md"),
    source!("skills/status/SKILL.md"),
    source!("skills/troubleshoot/SKILL.md"),
];

/// Names the contents: written last, so an interrupted write reads as stale.
const MARKER: &str = "version";
/// The version a manifest (`antigravity/plugin.json`,
/// `cursor/plugin.json`) carries in the source
/// tree; a written bundle carries the plugin's.
const UNSTAMPED: &str = "\"version\": \"0.0.0\"";
/// Cursor has no hook that can add context to a prompt, so its bundle
/// leaves out the prompt script and the capture module only it imports.
const PROMPT: [&str; 2] = ["prompt_recall.py", "record_capture.py"];

/// How a written bundle compares with the one this binary would write.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::core) enum Condition {
    Current,
    /// Written by a Mash whose plugin differed; `mash init` rewrites it.
    Stale,
    /// Marked current, but a file is gone or empty.
    Incomplete,
    Missing,
}

/// `~/.mash/plugin/opencode`, the folder Mash's `OpenCode` package reads, or
/// `~/.mash/plugin/antigravity`, the one `agy plugin install` copies, or
/// `~/.mash/plugin/cursor`, the one Mash copies into Cursor's plugins.
pub(in crate::core) fn directory(kind: Kind) -> Option<PathBuf> {
    crate::platform::mash_home().map(|home| home.join("plugin").join(kind.name()))
}

/// The folder a skill is written to for an agent that lists skills by bare
/// name: `save-memory` becomes `mash-save-memory`.
fn skill_name(name: &str) -> String {
    if name.starts_with("mash-") {
        name.to_owned()
    } else {
        format!("mash-{name}")
    }
}

/// A skill's text for such an agent: its frontmatter `name` matches the
/// folder, as `OpenCode` requires, and `/mash:NAME` reads `/mash-NAME`.
fn skill(name: &str, text: &str) -> String {
    let renamed = skill_name(name);
    let declared = format!("name: {name}");
    let mut frontmatter = 0;
    let mut output = String::with_capacity(text.len() + 64);
    for line in text.split_inclusive('\n') {
        let bare = line.trim_end_matches(['\r', '\n']);
        if bare == "---" {
            frontmatter += 1;
            output.push_str(line);
        } else if frontmatter == 1 && bare == declared {
            output.push_str("name: ");
            output.push_str(&renamed);
            output.push_str(&line[bare.len()..]);
        } else {
            output.push_str(&line.replace("/mash:", "/mash-"));
        }
    }
    output
}

/// The plugin's skills as Claude Code names them (`/mash:NAME`), each with
/// the first sentence of its description, at most 200 characters: what a
/// reflection's suggestions should not duplicate.
pub fn skills() -> Vec<(String, String)> {
    SOURCES
        .iter()
        .filter_map(|source| {
            let name = source
                .path
                .strip_prefix("skills/")?
                .strip_suffix("/SKILL.md")?;
            let description = source
                .text
                .lines()
                .find_map(|line| line.strip_prefix("description:"))
                .unwrap_or_default()
                .trim();
            let sentence = description
                .split_once(". ")
                .map_or(description, |(first, _)| first);
            let short: String = sentence.chars().take(200).collect();
            Some((format!("/mash:{name}"), short))
        })
        .collect()
}

/// The plugin version the bundled skills are stamped with.
fn plugin_version() -> String {
    #[derive(serde::Deserialize)]
    struct Stamp {
        plugin_version: String,
    }
    SOURCES
        .iter()
        .find(|source| source.path == "skills/history/contract.json")
        .and_then(|source| serde_json::from_str::<Stamp>(source.text).ok())
        .map_or_else(|| "0.0.0".to_owned(), |stamp| stamp.plugin_version)
}

/// The files of a bundle: path inside the folder, and contents.
fn files(kind: Kind) -> Vec<(String, String)> {
    let stamped =
        |text: &str| text.replace(UNSTAMPED, &format!("\"version\": \"{}\"", plugin_version()));
    let mut files: Vec<(String, String)> = SOURCES
        .iter()
        .filter_map(|source| {
            let (area, rest) = source.path.split_once('/')?;
            Some(match (area, kind) {
                // Antigravity reads the manifest from its own folder and
                // the hook definitions from the plugin's root.
                ("antigravity", Kind::Antigravity) if rest == "plugin.json" => {
                    (format!(".antigravity-plugin/{rest}"), stamped(source.text))
                }
                // Cursor reads the manifest from its own folder too, and the
                // hook definitions from `hooks/`.
                ("cursor", Kind::Cursor) if rest == "plugin.json" => {
                    (format!(".cursor-plugin/{rest}"), stamped(source.text))
                }
                ("cursor", Kind::Cursor) => (format!("hooks/{rest}"), source.text.to_owned()),
                ("antigravity", Kind::Antigravity) => (rest.to_owned(), source.text.to_owned()),
                ("antigravity" | "cursor", _) => return None,
                ("hooks", Kind::Cursor) if PROMPT.contains(&rest) => return None,
                ("skills", _) => {
                    let (name, file) = rest.split_once('/')?;
                    let text = if file == "SKILL.md" {
                        skill(name, source.text)
                    } else {
                        source.text.to_owned()
                    };
                    (format!("skills/{}/{file}", skill_name(name)), text)
                }
                _ => (source.path.to_owned(), source.text.to_owned()),
            })
        })
        .collect();
    files.sort();
    files
}

/// What the marker of a bundle with these files holds: a digest of every
/// path and its contents. An upgrade that leaves the plugin unchanged
/// therefore leaves a written bundle current.
fn digest(files: &[(String, String)]) -> String {
    let mut hasher = blake3::Hasher::new();
    for (path, text) in files {
        for part in [path, text] {
            hasher.update(&(part.len() as u64).to_le_bytes());
            hasher.update(part.as_bytes());
        }
    }
    hasher.finalize().to_hex().to_string()
}

/// Write `kind`'s bundle into `directory`, replacing an earlier one: skills
/// and scripts this binary no longer has are removed.
pub(in crate::core) fn write(kind: Kind, directory: &Path) -> std::io::Result<()> {
    let files = files(kind);
    std::fs::create_dir_all(directory)?;
    remove(&directory.join(MARKER))?;
    for owned in ["skills", "hooks"] {
        match std::fs::remove_dir_all(directory.join(owned)) {
            Err(error) if error.kind() != std::io::ErrorKind::NotFound => return Err(error),
            _ => {}
        }
    }
    for (path, text) in &files {
        let target = path
            .split('/')
            .fold(directory.to_path_buf(), |target, part| target.join(part));
        if let Some(parent) = target.parent() {
            std::fs::create_dir_all(parent)?;
        }
        std::fs::write(target, text)?;
    }
    std::fs::write(directory.join(MARKER), digest(&files))
}

/// Replace the folder `to` with a copy of the bundle written in `from`,
/// marker last: what `agy plugin install` does for Antigravity, done here
/// for Cursor. Only `to` itself is removed, link or folder; nothing beside
/// it is touched.
pub(in crate::core) fn copy(kind: Kind, from: &Path, to: &Path) -> std::io::Result<()> {
    match std::fs::symlink_metadata(to) {
        Ok(found) if found.is_dir() => std::fs::remove_dir_all(to)?,
        // A link to a folder is removed as a file, or on Windows as a folder.
        Ok(_) => std::fs::remove_file(to).or_else(|_| std::fs::remove_dir(to))?,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
        Err(error) => return Err(error),
    }
    let join = |root: &Path, path: &str| {
        path.split('/')
            .fold(root.to_path_buf(), |at, part| at.join(part))
    };
    for (path, _) in files(kind) {
        let target = join(to, &path);
        if let Some(parent) = target.parent() {
            std::fs::create_dir_all(parent)?;
        }
        std::fs::copy(join(from, &path), target)?;
    }
    std::fs::copy(from.join(MARKER), to.join(MARKER)).map(|_| ())
}

fn remove(path: &Path) -> std::io::Result<()> {
    match std::fs::remove_file(path) {
        Err(error) if error.kind() != std::io::ErrorKind::NotFound => Err(error),
        _ => Ok(()),
    }
}

/// Compare the bundle in `directory` with the one this binary writes for
/// `kind`.
pub(in crate::core) fn condition(kind: Kind, directory: &Path) -> Condition {
    let Ok(marker) = std::fs::read_to_string(directory.join(MARKER)) else {
        return if directory.exists() {
            Condition::Stale
        } else {
            Condition::Missing
        };
    };
    let files = files(kind);
    if marker.trim() != digest(&files) {
        return Condition::Stale;
    }
    let whole = files.iter().all(|(path, _)| {
        let target = path
            .split('/')
            .fold(directory.to_path_buf(), |target, part| target.join(part));
        target
            .metadata()
            .is_ok_and(|metadata| metadata.is_file() && metadata.len() > 0)
    });
    if whole {
        Condition::Current
    } else {
        Condition::Incomplete
    }
}

#[cfg(test)]
mod tests;
