//! The plugin Mash writes itself, for an agent that has no marketplace Mash
//! is in. The files are built into this binary and written under Mash's own
//! directory (`~/.mash/plugin/<agent>`); the agent's CLI is then told where
//! the folder is, so Mash still never edits the agent's settings.
//!
//! `OpenCode` is the one such agent so far. Its folder holds a small module
//! (`plugins/mash/opencode`), the hook scripts every agent runs, and the
//! skills. `OpenCode` has no plugin namespace, so each skill is written as
//! `mash-NAME` where Claude Code shows `/mash:NAME`.
use std::path::{Path, PathBuf};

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

/// Every file an `OpenCode` bundle is made from. A test compares this table
/// with the folders it names, so a new skill or hook script cannot be left
/// out.
const SOURCES: &[Source] = &[
    source!("opencode/index.js"),
    source!("opencode/package.json"),
    source!("hooks/file_context.py"),
    source!("hooks/prompt_recall.py"),
    source!("hooks/python.sh"),
    source!("hooks/recall_common.py"),
    source!("hooks/record_capture.py"),
    source!("hooks/record_recall.py"),
    source!("hooks/session_start.py"),
    source!("skills/dashboard/SKILL.md"),
    source!("skills/export/SKILL.md"),
    source!("skills/forget/SKILL.md"),
    source!("skills/handoff/SKILL.md"),
    source!("skills/mash-history/SKILL.md"),
    source!("skills/mash-history/contract.json"),
    source!("skills/note/SKILL.md"),
    source!("skills/recall/SKILL.md"),
    source!("skills/remember/SKILL.md"),
    source!("skills/resume/SKILL.md"),
    source!("skills/review/SKILL.md"),
    source!("skills/setup/SKILL.md"),
    source!("skills/standup/SKILL.md"),
    source!("skills/status/SKILL.md"),
];

/// Names the contents: written last, so an interrupted write reads as stale.
const MARKER: &str = "version";
/// The version `plugins/mash/opencode/package.json` carries in the source
/// tree; a written bundle carries the plugin's.
const UNSTAMPED: &str = "\"version\": \"0.0.0\"";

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

/// `~/.mash/plugin/opencode`, the folder `opencode plugin -g` is given.
pub(in crate::core) fn opencode_directory() -> Option<PathBuf> {
    crate::platform::mash_home().map(|home| home.join("plugin").join("opencode"))
}

/// The folder a skill is written to for `OpenCode`, which lists skills by
/// bare name: `note` becomes `mash-note`, and `mash-history` stays.
fn opencode_skill_name(name: &str) -> String {
    if name.starts_with("mash-") {
        name.to_owned()
    } else {
        format!("mash-{name}")
    }
}

/// A skill's text for `OpenCode`: its frontmatter `name` matches the folder,
/// as `OpenCode` requires, and `/mash:NAME` reads `/mash-NAME`.
fn opencode_skill(name: &str, text: &str) -> String {
    let renamed = opencode_skill_name(name);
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

/// The plugin version the bundled skills are stamped with.
fn plugin_version() -> String {
    #[derive(serde::Deserialize)]
    struct Stamp {
        plugin_version: String,
    }
    SOURCES
        .iter()
        .find(|source| source.path == "skills/mash-history/contract.json")
        .and_then(|source| serde_json::from_str::<Stamp>(source.text).ok())
        .map_or_else(|| "0.0.0".to_owned(), |stamp| stamp.plugin_version)
}

/// The files of an `OpenCode` bundle: path inside the folder, and contents.
fn opencode_files() -> Vec<(String, String)> {
    let mut files: Vec<(String, String)> = SOURCES
        .iter()
        .filter_map(|source| {
            let (area, rest) = source.path.split_once('/')?;
            Some(match area {
                "opencode" if rest == "package.json" => (
                    rest.to_owned(),
                    source
                        .text
                        .replace(UNSTAMPED, &format!("\"version\": \"{}\"", plugin_version())),
                ),
                "opencode" => (rest.to_owned(), source.text.to_owned()),
                "skills" => {
                    let (name, file) = rest.split_once('/')?;
                    let text = if file == "SKILL.md" {
                        opencode_skill(name, source.text)
                    } else {
                        source.text.to_owned()
                    };
                    (format!("skills/{}/{file}", opencode_skill_name(name)), text)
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

/// Write the `OpenCode` bundle into `directory`, replacing an earlier one:
/// skills and scripts this binary no longer has are removed.
pub(in crate::core) fn write_opencode(directory: &Path) -> std::io::Result<()> {
    let files = opencode_files();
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

fn remove(path: &Path) -> std::io::Result<()> {
    match std::fs::remove_file(path) {
        Err(error) if error.kind() != std::io::ErrorKind::NotFound => Err(error),
        _ => Ok(()),
    }
}

/// Compare the bundle in `directory` with the one this binary writes.
pub(in crate::core) fn opencode_condition(directory: &Path) -> Condition {
    let Ok(marker) = std::fs::read_to_string(directory.join(MARKER)) else {
        return if directory.exists() {
            Condition::Stale
        } else {
            Condition::Missing
        };
    };
    let files = opencode_files();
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
