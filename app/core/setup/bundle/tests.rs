use super::*;
use std::collections::{BTreeMap, BTreeSet};

fn plugin_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../plugins/mash")
}

/// Every file below `plugins/mash/<area>`, as the table spells paths.
fn tree(area: &str) -> BTreeSet<String> {
    fn walk(directory: &Path, prefix: &str, found: &mut BTreeSet<String>) {
        for entry in std::fs::read_dir(directory).unwrap() {
            let entry = entry.unwrap();
            let name = entry.file_name().into_string().unwrap();
            let path = format!("{prefix}/{name}");
            if entry.file_type().unwrap().is_dir() {
                walk(&entry.path(), &path, found);
            } else {
                found.insert(path);
            }
        }
    }
    let mut found = BTreeSet::new();
    walk(&plugin_root().join(area), area, &mut found);
    found
}

#[test]
fn bundle_table_lists_every_skill_hook_script_and_agent_file() {
    let mut expected = tree("skills");
    expected.extend(tree("opencode"));
    expected.extend(tree("antigravity"));
    expected.extend(tree("cursor"));
    // The scripts and their launcher; the hook definitions, the Python
    // project files and the tests are for the other agents and for CI.
    expected.extend(tree("hooks").into_iter().filter(|path| {
        let script = Path::new(path).extension().is_some_and(|kind| kind == "py");
        path.matches('/').count() == 1 && (script || path == "hooks/python.sh")
    }));
    let listed: BTreeSet<String> = SOURCES
        .iter()
        .map(|source| source.path.to_owned())
        .collect();
    assert_eq!(listed.len(), SOURCES.len(), "a file is listed twice");
    assert_eq!(listed, expected);
    // Every script the three hooks import is among them.
    for script in ["session_start.py", "prompt_recall.py", "file_context.py"] {
        let text = std::fs::read_to_string(plugin_root().join("hooks").join(script)).unwrap();
        for line in text.lines().filter(|line| line.starts_with("import ")) {
            let module = line["import ".len()..].split(' ').next().unwrap();
            if plugin_root().join(format!("hooks/{module}.py")).exists() {
                assert!(listed.contains(&format!("hooks/{module}.py")), "{module}");
            }
        }
    }
}

#[test]
fn bundle_skills_are_renamed_for_an_agent_without_a_namespace() {
    let text = "---\nname: note\ndescription: Use when the person runs /mash:note.\n---\n\nname: note\n`/mash:remember` saves anything.\r\n";
    assert_eq!(
        skill("note", text),
        "---\nname: mash-note\ndescription: Use when the person runs /mash-note.\n---\n\nname: note\n`/mash-remember` saves anything.\r\n"
    );
    assert_eq!(skill_name("mash-history"), "mash-history");
    let files = files(Kind::Opencode);
    let skills: Vec<_> = files
        .iter()
        .filter(|(path, _)| path.starts_with("skills/"))
        .collect();
    // Antigravity lists plugin skills by bare name too, and gets the same.
    let antigravity = super::files(Kind::Antigravity);
    let same: Vec<_> = antigravity
        .iter()
        .filter(|(path, _)| path.starts_with("skills/"))
        .collect();
    assert_eq!(skills, same);
    let skills: Vec<_> = skills
        .into_iter()
        .filter(|(path, _)| path.ends_with("/SKILL.md"))
        .collect();
    assert_eq!(skills.len(), tree("skills").len() - 1);
    for (path, text) in skills {
        // OpenCode loads a skill only when its name is lowercase words
        // joined by hyphens and equals its folder.
        let folder = path.split('/').nth(1).unwrap();
        assert!(folder.starts_with("mash-"), "{path}");
        assert!(
            folder
                .split('-')
                .all(|word| !word.is_empty() && word.bytes().all(|b| b.is_ascii_lowercase())),
            "{path}"
        );
        let mut lines = text.lines();
        assert_eq!(lines.next(), Some("---"), "{path}");
        let frontmatter: Vec<_> = lines.take_while(|line| *line != "---").collect();
        assert!(
            frontmatter.contains(&format!("name: {folder}").as_str()),
            "{path}"
        );
        assert!(
            frontmatter
                .iter()
                .any(|line| line.starts_with("description: ")),
            "{path}"
        );
        assert!(!text.contains("/mash:"), "{path}");
    }
    assert!(
        files
            .iter()
            .any(|(path, _)| path == "skills/mash-history/contract.json")
    );
}

#[derive(serde::Deserialize)]
struct Package {
    name: String,
    version: String,
    r#type: String,
    main: String,
}

#[test]
fn bundle_is_written_whole_and_judged_against_this_binary() {
    let home = tempfile::tempdir().unwrap();
    let directory = home.path().join("plugin/opencode");
    assert_eq!(condition(Kind::Opencode, &directory), Condition::Missing);
    write(Kind::Opencode, &directory).unwrap();
    assert_eq!(condition(Kind::Opencode, &directory), Condition::Current);
    for file in [
        "index.js",
        "hooks/python.sh",
        "hooks/session_start.py",
        "skills/mash-status/SKILL.md",
        "skills/mash-history/SKILL.md",
    ] {
        assert!(directory.join(file).is_file(), "{file}");
    }
    // The module OpenCode loads is named by a manifest carrying the
    // plugin's version, not the source tree's placeholder.
    let package: Package =
        serde_json::from_slice(&std::fs::read(directory.join("package.json")).unwrap()).unwrap();
    assert_eq!(
        (package.name.as_str(), package.r#type.as_str()),
        ("mash-opencode", "module")
    );
    assert_eq!(package.main, "index.js");
    assert_eq!(package.version, plugin_version());
    assert_ne!(package.version, "0.0.0");

    // A lost file leaves the marker but not a usable bundle.
    std::fs::remove_file(directory.join("hooks/python.sh")).unwrap();
    assert_eq!(condition(Kind::Opencode, &directory), Condition::Incomplete);
    // Another build's bundle is stale, and rewriting drops what it left.
    std::fs::write(directory.join(MARKER), "another build").unwrap();
    std::fs::create_dir_all(directory.join("skills/mash-retired")).unwrap();
    std::fs::write(directory.join("skills/mash-retired/SKILL.md"), "old").unwrap();
    assert_eq!(condition(Kind::Opencode, &directory), Condition::Stale);
    write(Kind::Opencode, &directory).unwrap();
    assert_eq!(condition(Kind::Opencode, &directory), Condition::Current);
    assert!(!directory.join("skills/mash-retired").exists());
    // A folder without the marker was not finished.
    std::fs::remove_file(directory.join(MARKER)).unwrap();
    assert_eq!(condition(Kind::Opencode, &directory), Condition::Stale);
}

#[derive(serde::Deserialize)]
struct Manifest {
    name: String,
    version: String,
    description: String,
    logo: String,
}

/// Antigravity's `hooks.json`: a named group, then each event's handlers.
/// An event that names the tools it is for nests its handlers under them.
type Hooks = BTreeMap<String, BTreeMap<String, Vec<serde_json::Value>>>;

#[derive(serde::Deserialize)]
struct Handler {
    r#type: String,
    command: String,
    timeout: u32,
}

#[derive(serde::Deserialize)]
struct Matched {
    matcher: String,
    hooks: Vec<Handler>,
}

#[test]
fn bundle_for_antigravity_is_a_plugin_agy_can_install() {
    let home = tempfile::tempdir().unwrap();
    let directory = home.path().join("plugin/antigravity");
    assert_eq!(condition(Kind::Antigravity, &directory), Condition::Missing);
    write(Kind::Antigravity, &directory).unwrap();
    assert_eq!(condition(Kind::Antigravity, &directory), Condition::Current);
    // It is not the bundle OpenCode gets, and neither passes for the other.
    assert_eq!(condition(Kind::Opencode, &directory), Condition::Stale);
    for absent in ["index.js", "package.json", "plugin.json", "mcp_config.json"] {
        assert!(!directory.join(absent).exists(), "{absent}");
    }
    assert_eq!(
        std::fs::read_dir(directory.join("skills")).unwrap().count(),
        13
    );

    let manifest: Manifest = serde_json::from_slice(
        &std::fs::read(directory.join(".antigravity-plugin/plugin.json")).unwrap(),
    )
    .unwrap();
    assert_eq!(manifest.name, "mash");
    assert_eq!(manifest.version, plugin_version());
    assert_ne!(manifest.version, "0.0.0");
    assert_ne!(manifest.description, "");
    // The logo, a copy of the dashboard's mark, is at the path the
    // manifest names.
    assert_eq!(manifest.logo, "assets/logo.svg");
    let logo = std::fs::read_to_string(directory.join(&manifest.logo)).unwrap();
    assert!(logo.starts_with("<svg "), "{logo}");

    // Each hook runs a script the bundle holds, by a path relative to the
    // plugin folder: Antigravity runs hook commands there, and older
    // versions set no variable naming it.
    let hooks: Hooks =
        serde_json::from_slice(&std::fs::read(directory.join("hooks.json")).unwrap()).unwrap();
    let events = &hooks["mash"];
    assert_eq!(
        events.keys().collect::<Vec<_>>(),
        ["PostToolUse", "PreInvocation", "SessionStart"]
    );
    for (event, script) in [
        ("SessionStart", "session_start.py"),
        ("PreInvocation", "prompt_recall.py"),
        ("PostToolUse", "file_context.py"),
    ] {
        let [entry] = events[event].as_slice() else {
            panic!("{event} has one entry");
        };
        // The file-read hook is for the two tools that read a file: the
        // CLI's `read_file` and the IDE's `view_file`.
        let handler: Handler = if event == "PostToolUse" {
            let matched: Matched = serde_json::from_value(entry.clone()).unwrap();
            assert_eq!(matched.matcher, "read_file|view_file");
            let [handler] = <[Handler; 1]>::try_from(matched.hooks)
                .unwrap_or_else(|_| panic!("{event} runs one command"));
            handler
        } else {
            serde_json::from_value(entry.clone()).unwrap()
        };
        assert_eq!(handler.r#type, "command");
        assert_eq!(
            handler.command,
            format!("sh ./hooks/python.sh ./hooks/{script}")
        );
        assert!(handler.timeout <= 5);
        assert!(directory.join("hooks").join(script).is_file(), "{script}");
    }
    // Everything those scripts import travels with them.
    for module in ["recall_common", "record_recall", "record_capture"] {
        assert!(directory.join(format!("hooks/{module}.py")).is_file());
    }

    // `agy plugin install` copies the folder, marker included, so a copy
    // is judged the same way; one left by another build is stale.
    std::fs::write(directory.join(MARKER), "another build").unwrap();
    assert_eq!(condition(Kind::Antigravity, &directory), Condition::Stale);
    write(Kind::Antigravity, &directory).unwrap();
    std::fs::remove_file(directory.join("hooks.json")).unwrap();
    assert_eq!(
        condition(Kind::Antigravity, &directory),
        Condition::Incomplete
    );
}

#[derive(serde::Deserialize)]
struct CursorManifest {
    name: String,
    version: String,
    description: String,
}

/// Cursor's `hooks/hooks.json`.
#[derive(serde::Deserialize)]
struct CursorHooks {
    version: u32,
    hooks: BTreeMap<String, Vec<CursorHandler>>,
}

#[derive(serde::Deserialize)]
struct CursorHandler {
    command: String,
    matcher: Option<String>,
    timeout: u32,
}

#[test]
fn bundle_for_cursor_is_a_plugin_in_cursors_format() {
    let home = tempfile::tempdir().unwrap();
    let directory = home.path().join("plugin").join("cursor");
    write(Kind::Cursor, &directory).unwrap();
    assert_eq!(condition(Kind::Cursor, &directory), Condition::Current);
    assert_eq!(condition(Kind::Antigravity, &directory), Condition::Stale);
    // No MCP server of its own (`mcp.json` carries the registration), no
    // prompt hook, and nothing of the other agents'.
    for absent in [
        "mcp.json",
        "hooks.json",
        "plugin.json",
        "index.js",
        "assets",
        "hooks/prompt_recall.py",
        "hooks/record_capture.py",
    ] {
        assert!(!directory.join(absent).exists(), "{absent}");
    }
    assert_eq!(
        std::fs::read_dir(directory.join("skills")).unwrap().count(),
        13
    );
    let note = directory.join("skills").join("mash-note").join("SKILL.md");
    let note = std::fs::read_to_string(note).unwrap();
    assert!(note.contains("\nname: mash-note\n"), "{note}");

    let manifest = directory.join(".cursor-plugin").join("plugin.json");
    let manifest: CursorManifest =
        serde_json::from_slice(&std::fs::read(manifest).unwrap()).unwrap();
    assert_eq!(manifest.name, "mash");
    assert_eq!(manifest.version, plugin_version());
    assert_ne!(manifest.version, "0.0.0");
    assert_ne!(manifest.description, "");

    // Each hook runs a script the bundle holds, by a path relative to the
    // plugin folder, which is where Cursor runs a plugin's hooks.
    let hooks = directory.join("hooks").join("hooks.json");
    let hooks: CursorHooks = serde_json::from_slice(&std::fs::read(hooks).unwrap()).unwrap();
    assert_eq!(hooks.version, 1);
    assert_eq!(
        hooks.hooks.keys().collect::<Vec<_>>(),
        ["postToolUse", "sessionStart"]
    );
    for (event, script, matcher) in [
        ("sessionStart", "session_start.py", None),
        ("postToolUse", "file_context.py", Some("Read")),
    ] {
        let [handler] = hooks.hooks[event].as_slice() else {
            panic!("{event} has one handler");
        };
        assert_eq!(
            handler.command,
            format!("sh ./hooks/python.sh ./hooks/{script}")
        );
        assert_eq!(handler.matcher.as_deref(), matcher);
        assert!(handler.timeout <= 5);
        let script = directory.join("hooks").join(script);
        let text = std::fs::read_to_string(script).unwrap();
        // Everything the script imports travels with it.
        for line in text.lines().filter(|line| line.starts_with("import ")) {
            let module = line["import ".len()..].split(' ').next().unwrap();
            if plugin_root().join(format!("hooks/{module}.py")).exists() {
                let module = directory.join("hooks").join(format!("{module}.py"));
                assert!(module.is_file(), "{}", module.display());
            }
        }
    }
}

#[test]
fn bundle_copy_replaces_only_the_folder_it_is_given() {
    let home = tempfile::tempdir().unwrap();
    let from = home.path().join("mash").join("cursor");
    let local = home.path().join("cursor").join("plugins").join("local");
    let to = local.join("mash");
    write(Kind::Cursor, &from).unwrap();
    // Someone else's local plugin sits beside Mash's.
    let theirs = local.join("theirs").join("SKILL.md");
    std::fs::create_dir_all(theirs.parent().unwrap()).unwrap();
    std::fs::write(&theirs, "theirs").unwrap();

    // Fresh: the folder and its parents are made, and the copy is current.
    assert_eq!(condition(Kind::Cursor, &to), Condition::Missing);
    copy(Kind::Cursor, &from, &to).unwrap();
    assert_eq!(condition(Kind::Cursor, &to), Condition::Current);
    assert_eq!(
        std::fs::read(to.join(".cursor-plugin").join("plugin.json")).unwrap(),
        std::fs::read(from.join(".cursor-plugin").join("plugin.json")).unwrap()
    );

    // Stale, with a file an earlier plugin left: replaced whole.
    std::fs::write(to.join(MARKER), "another build").unwrap();
    std::fs::write(to.join("retired.md"), "old").unwrap();
    assert_eq!(condition(Kind::Cursor, &to), Condition::Stale);
    copy(Kind::Cursor, &from, &to).unwrap();
    assert_eq!(condition(Kind::Cursor, &to), Condition::Current);
    assert!(!to.join("retired.md").exists());

    // Incomplete: a lost file comes back.
    std::fs::remove_file(to.join("hooks").join("python.sh")).unwrap();
    assert_eq!(condition(Kind::Cursor, &to), Condition::Incomplete);
    copy(Kind::Cursor, &from, &to).unwrap();
    assert_eq!(condition(Kind::Cursor, &to), Condition::Current);

    // A source that was never written copies nothing over a good folder's
    // marker: the copy fails and reads as unfinished, not current.
    let empty = home.path().join("mash").join("empty");
    assert!(copy(Kind::Cursor, &empty, &to).is_err());
    assert_ne!(condition(Kind::Cursor, &to), Condition::Current);
    assert_eq!(std::fs::read_to_string(&theirs).unwrap(), "theirs");
}

#[cfg(unix)]
#[test]
fn bundle_copy_replaces_a_link_without_touching_what_it_names() {
    let home = tempfile::tempdir().unwrap();
    let from = home.path().join("mash").join("cursor");
    write(Kind::Cursor, &from).unwrap();
    // A developer's link to a checkout, where Cursor's folder would be.
    let checkout = home.path().join("checkout");
    std::fs::create_dir_all(&checkout).unwrap();
    std::fs::write(checkout.join("kept.md"), "kept").unwrap();
    let to = home.path().join("local").join("mash");
    std::fs::create_dir_all(to.parent().unwrap()).unwrap();
    std::os::unix::fs::symlink(&checkout, &to).unwrap();
    copy(Kind::Cursor, &from, &to).unwrap();
    assert!(std::fs::symlink_metadata(&to).unwrap().is_dir());
    assert_eq!(condition(Kind::Cursor, &to), Condition::Current);
    assert_eq!(
        std::fs::read_to_string(checkout.join("kept.md")).unwrap(),
        "kept"
    );
}
