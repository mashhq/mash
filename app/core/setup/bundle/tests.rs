use super::*;
use std::collections::BTreeSet;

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
fn bundle_table_lists_every_skill_hook_script_and_opencode_file() {
    let mut expected = tree("skills");
    expected.extend(tree("opencode"));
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
        opencode_skill("note", text),
        "---\nname: mash-note\ndescription: Use when the person runs /mash-note.\n---\n\nname: note\n`/mash-remember` saves anything.\r\n"
    );
    assert_eq!(opencode_skill_name("mash-history"), "mash-history");
    let files = opencode_files();
    let skills: Vec<_> = files
        .iter()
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
    assert_eq!(opencode_condition(&directory), Condition::Missing);
    write_opencode(&directory).unwrap();
    assert_eq!(opencode_condition(&directory), Condition::Current);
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
    assert_eq!(opencode_condition(&directory), Condition::Incomplete);
    // Another build's bundle is stale, and rewriting drops what it left.
    std::fs::write(directory.join(MARKER), "another build").unwrap();
    std::fs::create_dir_all(directory.join("skills/mash-retired")).unwrap();
    std::fs::write(directory.join("skills/mash-retired/SKILL.md"), "old").unwrap();
    assert_eq!(opencode_condition(&directory), Condition::Stale);
    write_opencode(&directory).unwrap();
    assert_eq!(opencode_condition(&directory), Condition::Current);
    assert!(!directory.join("skills/mash-retired").exists());
    // A folder without the marker was not finished.
    std::fs::remove_file(directory.join(MARKER)).unwrap();
    assert_eq!(opencode_condition(&directory), Condition::Stale);
}
