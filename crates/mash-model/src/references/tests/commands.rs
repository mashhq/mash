//! Commands and dialogue as agents recorded them, with invented content.
use super::super::*;
use super::recall::{ATLAS, atlas, chat, keys, run};
use crate::{provider::Provider, tools::Activity};
use serde_json::json;

#[test]
fn commits_with_here_document_messages_are_made() {
    for command in [
        "git commit -F - <<'EOF'\nFix the reader (and its tests)\n\nBody; with && signs\nEOF",
        "git add -A && git commit -m \"$(cat <<'EOF'\nFix the reader\n\nMore ) text\nEOF\n)\"",
    ] {
        let rows = run(
            &atlas(Provider::ClaudeCode),
            &[(
                "Bash",
                json!({"command": command}),
                "[main 1a2b3c4] Fix the reader\n 1 file changed",
            )],
        );
        assert_eq!(
            keys(&rows),
            [("commit", ATLAS, "1a2b3c4", Relation::Made)],
            "{command}"
        );
    }
}

#[test]
fn a_quiet_commit_is_made_only_when_its_chain_prints_head() {
    let made = |command: &str, output: &str| {
        keys(&run(
            &atlas(Provider::ClaudeCode),
            &[("Bash", json!({"command": command}), output)],
        ))
        .into_iter()
        .filter(|row| row.3 == Relation::Made)
        .map(|row| (row.1.to_owned(), row.2.to_owned()))
        .collect::<Vec<_>>()
    };
    assert_eq!(
        made(
            "cd /work/trees/topic && git add . && git commit -qm 'Fix' && git log --oneline -1",
            " M a.rs\n9f8e7d6 Fix\n"
        ),
        [(ATLAS.to_owned(), "9f8e7d6".to_owned())]
    );
    assert_eq!(
        made(
            "git commit -q -m Fix && git rev-parse --short HEAD",
            "0a1b2c3\n"
        ),
        [(ATLAS.to_owned(), "0a1b2c3".to_owned())]
    );
    for (command, output) in [
        // A failed commit would leave the old HEAD to print.
        (
            "git commit -qm Fix; git log --oneline -1",
            "9f8e7d6 Older\n",
        ),
        // Several commits listed: which one is new is not said.
        (
            "git commit -qm Fix && git log --oneline -3",
            "9f8e7d6 Fix\n1234567 Older\n",
        ),
        (
            "git commit -qm Fix && git log --oneline -1",
            "9f8e7d6 Fix\n7654321 hook output\n",
        ),
        (
            "git log --oneline -1 && git commit -qm Fix && git log --oneline -1",
            "1234567 Old\n9f8e7d6 Fix\n",
        ),
    ] {
        assert_eq!(made(command, output), Vec::new(), "{command}");
    }
    // Pushing HEAD right after a quiet commit names the new tip.
    assert_eq!(
        made(
            "git commit -qm Fix && git push origin HEAD:main",
            "To github.com:example/atlas.git\n   1234567..89abcde  HEAD -> main\n"
        ),
        [(ATLAS.to_owned(), "89abcde".to_owned())]
    );
    for command in [
        // A named branch may not be the one checked out.
        "git commit -qm Fix && git push origin release",
        "git commit -qm Fix; git push",
    ] {
        assert_eq!(
            made(command, "   1234567..89abcde  main -> main\n"),
            Vec::new(),
            "{command}"
        );
    }
    // Made where no recorded checkout is: filed under that folder.
    assert_eq!(
        made(
            "cd /scratch/demo && git commit -m 'x'",
            "[main (root-commit) 5e6f7a8] x\n"
        ),
        [("/scratch/demo".to_owned(), "5e6f7a8".to_owned())]
    );
}

#[test]
fn claude_code_shells_keep_a_cd_inside_the_project_only() {
    let output = "[main 1a2b3c4] Fix\n";
    let rows = run(
        &atlas(Provider::ClaudeCode),
        &[
            ("Bash", json!({"command":"cd src"}), ""),
            ("Bash", json!({"command":"git commit -m Fix"}), output),
        ],
    );
    assert_eq!(keys(&rows), [("commit", ATLAS, "1a2b3c4", Relation::Made)]);
    // Left the project: Claude Code may have moved it back, so the next
    // command's folder is unknown.
    let rows = run(
        &atlas(Provider::ClaudeCode),
        &[
            ("Bash", json!({"command":"cd /work/globe"}), ""),
            ("Bash", json!({"command":"git commit -m Fix"}), output),
        ],
    );
    assert_eq!(rows, Vec::new());
}

#[test]
fn codex_wrapped_and_vector_commands_are_read() {
    let activity = Activity::call(Some("commandExecution"), Some("x"), None);
    let item = json!({"type":"commandExecution","command":"/bin/bash -lc \"git commit -m 'Fix the reader'\"","cwd":"/work/trees/topic","exitCode":0,"aggregatedOutput":"[topic 0f1e2d3] Fix the reader\n"}).to_string();
    let rows = extract(
        &atlas(Provider::Codex),
        &[Message {
            id: "item",
            dialogue: "",
            content: &item,
            tools: &activity,
        }],
    );
    assert_eq!(keys(&rows), [("commit", ATLAS, "0f1e2d3", Relation::Made)]);
    for (code, expected) in [(0, 1), (1, 0)] {
        let output =
            json!({"output":"[main 0f1e2d3] Fix\n","metadata":{"exit_code":code}}).to_string();
        // Older sessions recorded the argument vector.
        let rows = run(
            &atlas(Provider::Codex),
            &[(
                "shell",
                json!({"command":["bash","-lc","git commit -m Fix"],"workdir":"/work/atlas"}),
                &output,
            )],
        );
        assert_eq!(rows.len(), expected, "exit {code}");
    }
}

#[test]
fn created_items_are_made_and_printed_addresses_are_mentioned() {
    let url = "https://github.com/example/atlas/pull/42";
    for command in [
        "gh pr create --fill",
        "docker exec -w /work box gh pr create --repo example/atlas --fill",
        "set -e\nrestore() { gh auth switch; }\ntrap restore EXIT\ngh pr create --fill",
    ] {
        let rows = run(
            &atlas(Provider::ClaudeCode),
            &[("Bash", json!({"command": command}), &format!("{url}\n"))],
        );
        assert_eq!(
            keys(&rows),
            [(
                "pull_request",
                ATLAS,
                "github.com/example/atlas#42",
                Relation::Made
            )],
            "{command}"
        );
    }
    // A landing script's report names the request it queued: mentioned.
    let rows = run(
        &atlas(Provider::ClaudeCode),
        &[(
            "Bash",
            json!({"command":"tools/land.sh topic --wait"}),
            &format!("Queued: {url}\n{url}\n"),
        )],
    );
    assert_eq!(
        keys(&rows),
        [(
            "pull_request",
            ATLAS,
            "github.com/example/atlas#42",
            Relation::Mentioned
        )]
    );
    // An address inside printed text, such as a file or another chat shown
    // by a command, is not the command's report.
    assert_eq!(
        run(
            &atlas(Provider::ClaudeCode),
            &[(
                "Bash",
                json!({"command":"cat notes.md"}),
                &format!("- see {url} for details\n\"url\":\"{url}\"")
            )]
        ),
        Vec::new()
    );
    // A listing of many items is not about any of them.
    let listing = (1..=6)
        .map(|n| format!("https://github.com/example/atlas/issues/{n}"))
        .collect::<Vec<_>>()
        .join("\n");
    assert_eq!(
        run(
            &atlas(Provider::ClaudeCode),
            &[("Bash", json!({"command":"cat CHANGES"}), &listing)]
        ),
        Vec::new()
    );
}

#[test]
fn gh_commands_name_items_in_the_folders_github_repository() {
    let named = |chat: &Chat<'_>, command: &str| {
        keys(&run(chat, &[("Bash", json!({"command": command}), "")]))
            .into_iter()
            .map(|row| (row.0.to_owned(), row.2.to_owned()))
            .collect::<Vec<_>>()
    };
    let here = atlas(Provider::ClaudeCode);
    assert_eq!(
        named(&here, "gh pr view 42 --comments"),
        [(
            "pull_request".to_owned(),
            "github.com/example/atlas#42".to_owned()
        )]
    );
    assert_eq!(
        named(&here, "gh issue view -R example/globe 7"),
        [("issue".to_owned(), "github.com/example/globe#7".to_owned())]
    );
    assert_eq!(
        named(&here, "gh pr diff 5 --repo other/place"),
        [(
            "pull_request".to_owned(),
            "github.com/other/place#5".to_owned()
        )]
    );
    assert_eq!(
        named(&here, "cd /work/globe && gh pr merge 9 --squash"),
        [(
            "pull_request".to_owned(),
            "github.com/example/globe#9".to_owned()
        )]
    );
    // A folder without a GitHub address, an unknown verb or no number.
    let plain = chat(Provider::ClaudeCode, "/work/plain", None);
    assert_eq!(named(&plain, "gh pr view 42"), Vec::new());
    assert_eq!(named(&here, "gh pr list --limit 42"), Vec::new());
    assert_eq!(named(&here, "gh pr view --json url"), Vec::new());
}

#[test]
fn dialogue_commits_follow_the_words_that_report_them() {
    let activity = Activity::default();
    let rows = extract(
        &atlas(Provider::Codex),
        &[Message {
            id: "m",
            dialogue: "Pushed `1a2b3c4` and `5d6e7f8`. Implemented and pushed as **9a8b7c6**. The branch was defaced quickly; build `abc1234` passed.",
            content: "",
            tools: &activity,
        }],
    );
    let found: Vec<_> = rows.iter().map(|r| r.key.as_str()).collect();
    assert_eq!(found, ["1a2b3c4", "5d6e7f8", "9a8b7c6"]);
}
