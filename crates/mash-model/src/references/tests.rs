use super::*;
use crate::{provider::Provider, tools::Activity};
use proptest::prelude::*;

mod commands;
mod recall;
use serde_json::json;

fn chat(provider: Provider) -> Chat<'static> {
    Chat {
        provider,
        repository: Some("git@github.com:Example/Atlas.git"),
        folder: Some("/work/atlas"),
        main_folder: None,
        places: &[],
    }
}

fn one(provider: Provider, name: &str, input: serde_json::Value) -> Vec<Reference> {
    let mut activity = Activity::call(Some(name), Some("call"), None);
    activity.tool_calls[0].input = Some(input);
    extract(
        &chat(provider),
        &[Message {
            id: "message",
            dialogue: "",
            content: "",
            tools: &activity,
        }],
    )
}

#[test]
fn claude_edit_write_multiedit_notebook_and_read_arguments() {
    for (name, field, relation) in [
        ("Edit", "file_path", Relation::Edited),
        ("Write", "file_path", Relation::Edited),
        ("MultiEdit", "file_path", Relation::Edited),
        ("NotebookEdit", "notebook_path", Relation::Edited),
        ("Read", "file_path", Relation::Read),
    ] {
        let rows = one(
            Provider::ClaudeCode,
            name,
            json!({field: "/work/atlas/src/reads.rs"}),
        );
        assert_eq!(rows.len(), 1, "{name}");
        assert_eq!(
            (&*rows[0].key, rows[0].relation),
            ("src/reads.rs", relation)
        );
    }
}

#[test]
fn each_agents_recorded_file_read_shape() {
    for (provider, name, input) in [
        (
            Provider::Opencode,
            "read",
            json!({"filePath":"/work/atlas/a.rs"}),
        ),
        (
            Provider::Copilot,
            "read_file",
            json!({"path":"/work/atlas/a.rs"}),
        ),
        (Provider::Cursor, "read_file", json!({"path":"a.rs"})),
        (
            Provider::Antigravity,
            "view_file",
            json!({"TargetFile":"/work/atlas/a.rs"}),
        ),
    ] {
        let rows = one(provider, name, input);
        assert_eq!(rows.len(), 1, "{provider}");
        assert_eq!(rows[0].relation, Relation::Read);
    }
}

#[test]
fn codex_freeform_patch_and_native_file_change() {
    let rows = one(
        Provider::Codex,
        "functions.apply_patch",
        json!(
            "*** Begin Patch\n*** Update File: src/a.rs\n@@\n-a\n+b\n*** Add File: src/b.rs\n+b\n*** End Patch"
        ),
    );
    assert_eq!(rows.len(), 2);
    let activity = Activity::call(Some("fileChange"), Some("change"), None);
    let rows = extract(
        &chat(Provider::Codex),
        &[Message {
            id: "change",
            dialogue: "",
            content: r#"{"type":"fileChange","changes":[{"path":"/work/atlas/src/a.rs","kind":{"type":"update"},"diff":"not indexed"}]}"#,
            tools: &activity,
        }],
    );
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].key, "src/a.rs");
}

#[test]
fn native_command_execution_extracts_only_successful_commit_identifier() {
    let activity = Activity::call(Some("commandExecution"), Some("commit"), None);
    let body = json!({"type":"commandExecution","command":"git commit -m done","cwd":"/work/atlas","exitCode":0,"aggregatedOutput":"[main abc1234] done\nprivate output"}).to_string();
    let rows = extract(
        &chat(Provider::Codex),
        &[Message {
            id: "commit",
            dialogue: "",
            content: &body,
            tools: &activity,
        }],
    );
    assert_eq!(rows.len(), 1);
    assert_eq!(
        (&*rows[0].key, rows[0].relation),
        ("abc1234", Relation::Made)
    );
}

#[test]
fn made_requires_the_corresponding_command_and_an_exact_result_line() {
    let call = Activity::call(
        Some("Bash"),
        Some("c"),
        Some(&json!({"command":"gh pr create --title done"})),
    );
    let result = Activity::result(Some("c"), Some(false));
    let rows = extract(
        &chat(Provider::ClaudeCode),
        &[
            Message {
                id: "call",
                dialogue: "",
                content: "",
                tools: &call,
            },
            Message {
                id: "result",
                dialogue: "",
                content: "https://github.com/Example/Atlas/pull/42\nnot indexed",
                tools: &result,
            },
        ],
    );
    assert_eq!(rows.len(), 1);
    assert_eq!(
        (&*rows[0].message_id, &*rows[0].key, rows[0].relation),
        ("result", "github.com/example/atlas#42", Relation::Made)
    );
    assert_eq!(
        one(
            Provider::ClaudeCode,
            "Bash",
            json!({"command":"cat src/a.rs"})
        ),
        Vec::<Reference>::new()
    );
}

#[test]
fn dialogue_uses_urls_and_explicit_commit_context_never_bare_numbers() {
    let activity = Activity::default();
    let rows = extract(
        &chat(Provider::Codex),
        &[Message {
            id: "m",
            dialogue: "#42 `deadbeef` 1234567 commit `ABC1234` https://github.com/Example/Atlas/issues/8",
            content: "",
            tools: &activity,
        }],
    );
    assert_eq!(rows.len(), 2);
    assert!(rows.iter().any(|r| r.key == "abc1234"));
    assert!(rows.iter().any(|r| r.key == "github.com/example/atlas#8"));
}

#[test]
fn paths_stay_inside_the_checkout_and_windows_folder_keys_compare() {
    for path in [
        "../outside",
        "/work/atlas-other/a.rs",
        "/work/atlas/../secret",
        "C:\\other\\a.rs",
    ] {
        assert!(
            one(Provider::ClaudeCode, "Edit", json!({"file_path":path})).is_empty(),
            "{path}"
        );
    }
    let chat = Chat {
        folder: Some(r"C:\Work\Atlas"),
        main_folder: Some(r"C:\Main\Atlas"),
        ..chat(Provider::Codex)
    };
    assert_eq!(
        files::path(&chat, r"\\?\C:\WORK\ATLAS\src\A.rs", None).as_deref(),
        Some("src/a.rs")
    );
    let subfolder = Chat {
        folder: Some("/work/atlas/src"),
        main_folder: Some("/work/atlas"),
        ..chat
    };
    assert_eq!(
        files::path(&subfolder, "a.rs", None).as_deref(),
        Some("src/a.rs")
    );
}

#[test]
fn filters_validate_and_normalize_identifiers() {
    assert_eq!(
        Filter::new(Kind::PullRequest, "Example/Atlas#42")
            .unwrap()
            .key,
        "github.com/example/atlas#42"
    );
    assert!(Filter::new(Kind::Issue, "https://github.com/example/atlas/pull/42").is_err());
    assert!(Filter::new(Kind::Commit, "abc123").is_err());
    assert!(Filter::new(Kind::File, "../a").is_err());
}

#[test]
fn private_dialogue_and_secret_file_names_never_become_keys() {
    let activity = Activity::default();
    let rows = extract(
        &chat(Provider::Codex),
        &[Message {
            id: "private",
            dialogue: "<private>commit abc1234 https://github.com/example/atlas/pull/42</private>",
            content: "",
            tools: &activity,
        }],
    );
    assert_eq!(rows, Vec::<Reference>::new());
    let secret = format!("/work/atlas/ghp_{}.rs", "a".repeat(36));
    assert_eq!(
        one(Provider::ClaudeCode, "Edit", json!({"file_path":secret})),
        Vec::<Reference>::new()
    );
}

#[test]
fn quoted_commands_failed_results_and_ambiguous_pairs_are_not_made() {
    let result = Activity::result(Some("c"), Some(false));
    for command in [
        "echo 'git commit'",
        "printf 'hello; git commit'",
        "cat results",
        "cd \"$DIR\" && git commit -m done",
        "git commit -m done; git cherry-pick abc",
    ] {
        let call = Activity::call(Some("Bash"), Some("c"), Some(&json!({"command":command})));
        let rows = extract(
            &chat(Provider::ClaudeCode),
            &[
                Message {
                    id: "c",
                    dialogue: "",
                    content: "",
                    tools: &call,
                },
                Message {
                    id: "r",
                    dialogue: "",
                    content: "[main abc1234] done",
                    tools: &result,
                },
            ],
        );
        assert_eq!(rows, Vec::<Reference>::new(), "{command}");
    }
    let call = Activity::call(
        Some("Bash"),
        Some("c"),
        Some(&json!({"command":"git commit -m done"})),
    );
    let failed = Activity::result(Some("c"), Some(true));
    let rows = extract(
        &chat(Provider::ClaudeCode),
        &[
            Message {
                id: "c",
                dialogue: "",
                content: "",
                tools: &call,
            },
            Message {
                id: "r",
                dialogue: "",
                content: "[main abc1234] done",
                tools: &failed,
            },
        ],
    );
    assert_eq!(rows, Vec::<Reference>::new());
    let rows = extract(
        &chat(Provider::ClaudeCode),
        &[
            Message {
                id: "c",
                dialogue: "",
                content: "",
                tools: &call,
            },
            Message {
                id: "other",
                dialogue: "",
                content: "",
                tools: &call,
            },
            Message {
                id: "r",
                dialogue: "",
                content: "[main abc1234] done",
                tools: &result,
            },
        ],
    );
    assert_eq!(rows, Vec::<Reference>::new());
}

#[test]
fn combined_results_and_private_outputs_do_not_claim_made_identifiers() {
    let call = Activity::call(
        Some("Bash"),
        Some("c"),
        Some(&json!({"command":"git commit -m done"})),
    );
    let result = Activity::result(Some("c"), Some(false));
    let mut combined = result.clone();
    combined
        .tool_results
        .extend(Activity::result(Some("other"), Some(false)).tool_results);
    for (tools, content) in [
        (&combined, "[main abc1234] done"),
        (&result, "<private>[main abc1234] done</private>"),
    ] {
        let rows = extract(
            &chat(Provider::ClaudeCode),
            &[
                Message {
                    id: "call",
                    dialogue: "",
                    content: "",
                    tools: &call,
                },
                Message {
                    id: "result",
                    dialogue: "",
                    content,
                    tools,
                },
            ],
        );
        assert_eq!(rows, Vec::<Reference>::new());
    }
}

#[test]
fn codex_text_block_results_keep_exact_identifiers_and_ignore_nontext_blocks() {
    let call = Activity::call(
        Some("functions.exec_command"),
        Some("c"),
        Some(&json!({"cmd":"git commit -m done"})),
    );
    let result = Activity::result(Some("c"), None);
    let content = json!([
        {"type":"input_text", "text":"Script completed\nOutput:\n[main abc1234] done"},
        {"type":"text", "text":"[main abc1234] done"},
        {"type":"image", "text":"[main deadbeef] must not become a reference"}
    ])
    .to_string();
    let rows = extract(
        &chat(Provider::Codex),
        &[
            Message {
                id: "call",
                dialogue: "",
                content: "",
                tools: &call,
            },
            Message {
                id: "result",
                dialogue: "",
                content: &content,
                tools: &result,
            },
        ],
    );
    assert_eq!(rows.len(), 1);
    assert_eq!(
        (&*rows[0].key, rows[0].relation),
        ("abc1234", Relation::Made)
    );
    assert_eq!(rows[0].message_id, "result");
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(64))]
    #[test]
    fn references_have_evidence_and_extraction_is_repeatable(id in "[a-z]{1,20}", text in ".{0,1000}") {
        let tools = Activity::default();
        let messages = [Message { id: &id, dialogue: &text, content: &text, tools: &tools }];
        let first = extract(&chat(Provider::Codex), &messages);
        prop_assert!(first.iter().all(|r| r.message_id == id));
        prop_assert_eq!(&first, &extract(&chat(Provider::Codex), &messages));
        let unique: std::collections::BTreeSet<_> = first.iter().collect();
        prop_assert_eq!(first.len(), unique.len());
    }
    #[test]
    fn commands_and_outputs_of_any_text_never_panic(command in ".{0,300}", output in ".{0,300}") {
        let call = Activity::call(Some("Bash"), Some("c"), Some(&serde_json::json!({"command": command})));
        let result = Activity::result(Some("c"), Some(false));
        let messages = [
            Message { id: "c", dialogue: "", content: "", tools: &call },
            Message { id: "r", dialogue: &output, content: &output, tools: &result },
        ];
        let _ = extract(&chat(Provider::ClaudeCode), &messages);
    }
    #[test]
    fn accepted_file_paths_cannot_escape(raw in ".{0,300}") {
        if let Some(path) = files::path(&chat(Provider::Codex), &raw, None) {
            prop_assert!(!path.starts_with('/'));
            prop_assert!(!path.contains('\\'));
            prop_assert!(path.split('/').all(|part| !matches!(part, ".." | "." | "")));
        }
    }
}
