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
type Hooks = BTreeMap<String, BTreeMap<String, Vec<Handler>>>;

#[derive(serde::Deserialize)]
struct Handler {
    r#type: String,
    command: String,
    timeout: u32,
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
    for absent in [
        "index.js",
        "package.json",
        "plugin.json",
        "mcp_config.json",
        "hooks/file_context.py",
    ] {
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
        ["PreInvocation", "SessionStart"]
    );
    for (event, script) in [
        ("SessionStart", "session_start.py"),
        ("PreInvocation", "prompt_recall.py"),
    ] {
        let [handler] = events[event].as_slice() else {
            panic!("{event} has one handler");
        };
        assert_eq!(handler.r#type, "command");
        assert_eq!(
            handler.command,
            format!("sh ./hooks/python.sh ./hooks/{script}")
        );
        assert!(handler.timeout <= 5);
        assert!(directory.join("hooks").join(script).is_file(), "{script}");
    }
    // Everything those two scripts import travels with them.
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
