//! Shapes measured in real histories, with invented content.
use super::super::*;
use crate::{provider::Provider, tools::Activity};
use serde_json::json;

pub(super) const ATLAS: &str = "github.com/example/atlas";

/// Other chats on the machine: the main checkout, a worktree a chat started
/// in, and a second repository.
const PLACES: [Place<'static>; 3] = [
    Place {
        folder: Some("/work/atlas"),
        main_folder: None,
        repository: Some("git@github.com:Example/Atlas.git"),
        latest: 0,
    },
    Place {
        folder: Some("/work/trees/topic"),
        main_folder: Some("/work/atlas"),
        repository: Some("git@github.com:Example/Atlas.git"),
        latest: 0,
    },
    Place {
        folder: Some("/work/globe"),
        main_folder: None,
        repository: Some("https://github.com/example/globe"),
        latest: 0,
    },
];

pub(super) fn chat(
    provider: Provider,
    folder: &'static str,
    repository: Option<&'static str>,
) -> Chat<'static> {
    Chat {
        provider,
        repository,
        folder: Some(folder),
        main_folder: None,
        places: &PLACES,
    }
}

pub(super) fn atlas(provider: Provider) -> Chat<'static> {
    chat(
        provider,
        "/work/atlas",
        Some("https://github.com/example/atlas.git"),
    )
}

/// A call and its result, as two messages the way agents record them.
pub(super) fn run(chat: &Chat<'_>, calls: &[(&str, serde_json::Value, &str)]) -> Vec<Reference> {
    let mut activities = Vec::new();
    for (at, (name, input, _)) in calls.iter().enumerate() {
        let id = format!("c{at}");
        activities.push((
            Activity::call(Some(name), Some(&id), Some(input)),
            Activity::result(Some(&id), Some(false)),
        ));
    }
    let ids: Vec<_> = (0..calls.len())
        .map(|at| (format!("call{at}"), format!("result{at}")))
        .collect();
    let mut messages = Vec::new();
    for (at, ((call, result), (call_id, result_id))) in activities.iter().zip(&ids).enumerate() {
        messages.push(Message {
            id: call_id,
            dialogue: "",
            content: "",
            tools: call,
        });
        messages.push(Message {
            id: result_id,
            dialogue: "",
            content: calls[at].2,
            tools: result,
        });
    }
    extract(chat, &messages)
}

pub(super) fn keys(rows: &[Reference]) -> Vec<(&str, &str, &str, Relation)> {
    rows.iter()
        .map(|r| {
            (
                r.kind.as_str(),
                r.repository.as_str(),
                r.key.as_str(),
                r.relation,
            )
        })
        .collect()
}

fn edit(chat: &Chat<'_>, path: &str) -> Vec<Reference> {
    run(chat, &[("Edit", json!({"file_path": path}), "")])
}

#[test]
fn agent_worktrees_inside_a_checkout_keep_the_checkouts_paths() {
    let rows = edit(
        &atlas(Provider::ClaudeCode),
        "/work/atlas/.claude/worktrees/agent-a1/src/reads.rs",
    );
    assert_eq!(
        keys(&rows),
        [("file", ATLAS, "src/reads.rs", Relation::Edited)]
    );
    // A subagent recorded inside such a worktree after it was removed, so
    // Git gave no address: the checkout it sits in names the repository.
    let inside = chat(
        Provider::ClaudeCode,
        "/work/atlas/.claude/worktrees/agent-b2",
        None,
    );
    let rows = edit(
        &inside,
        "/work/atlas/.claude/worktrees/agent-b2/src/reads.rs",
    );
    assert_eq!(
        keys(&rows),
        [("file", ATLAS, "src/reads.rs", Relation::Edited)]
    );
    assert_eq!(
        edit(&atlas(Provider::ClaudeCode), "/work/atlas/.git/config"),
        Vec::new()
    );
}

#[test]
fn paths_in_checkouts_other_chats_recorded_find_their_repository() {
    let here = atlas(Provider::ClaudeCode);
    assert_eq!(
        keys(&edit(&here, "/work/trees/topic/src/reads.rs")),
        [("file", ATLAS, "src/reads.rs", Relation::Edited)]
    );
    assert_eq!(
        keys(&edit(&here, "/work/globe/map.rs")),
        [(
            "file",
            "github.com/example/globe",
            "map.rs",
            Relation::Edited
        )]
    );
    // A sibling folder no chat recorded is not guessed to be a worktree.
    assert_eq!(
        edit(&here, "/work/trees/unrecorded/src/reads.rs"),
        Vec::new()
    );
    assert_eq!(edit(&here, "/tmp/scratch/notes.md"), Vec::new());
}

#[test]
fn a_subfolder_recorded_as_a_checkout_keeps_the_checkouts_paths() {
    // Indexed before main checkouts were recorded: a chat in a subfolder.
    let places = [
        PLACES[0],
        Place {
            folder: Some("/work/atlas/web"),
            main_folder: None,
            repository: Some("git@github.com:Example/Atlas.git"),
            latest: 0,
        },
    ];
    let here = Chat {
        places: &places,
        ..chat(
            Provider::Codex,
            "/work/atlas/web",
            Some("https://github.com/example/atlas"),
        )
    };
    assert_eq!(
        keys(&edit_codex(&here, "/work/atlas/web/src/a.ts")),
        [("file", ATLAS, "web/src/a.ts", Relation::Edited)]
    );
}

fn edit_codex(chat: &Chat<'_>, path: &str) -> Vec<Reference> {
    let activity = Activity::call(Some("fileChange"), Some("change"), None);
    let item = json!({"type":"fileChange","changes":[{"path": path}]}).to_string();
    extract(
        chat,
        &[Message {
            id: "change",
            dialogue: "",
            content: &item,
            tools: &activity,
        }],
    )
}

#[test]
fn chats_disagreeing_about_a_folders_address_place_nothing_there() {
    let places = [
        Place {
            folder: Some("/work/shared"),
            main_folder: None,
            repository: Some("github.com/one/a"),
            latest: 0,
        },
        Place {
            folder: Some("/work/shared"),
            main_folder: None,
            repository: Some("github.com/two/b"),
            latest: 0,
        },
    ];
    let here = Chat {
        places: &places,
        ..atlas(Provider::ClaudeCode)
    };
    assert_eq!(edit(&here, "/work/shared/a.rs"), Vec::new());
    // A repository renamed or moved keeps its folder: the latest name holds.
    let places = [
        Place {
            folder: Some("/work/shared"),
            main_folder: None,
            repository: Some("github.com/early/atlas"),
            latest: 2,
        },
        Place {
            folder: Some("/work/shared"),
            main_folder: None,
            repository: Some("github.com/example/atlas"),
            latest: 3,
        },
        Place {
            folder: Some("/work/shared"),
            main_folder: None,
            repository: Some("github.com/early/atlas"),
            latest: 1,
        },
    ];
    let here = Chat {
        places: &places,
        ..atlas(Provider::ClaudeCode)
    };
    assert_eq!(
        keys(&edit(&here, "/work/shared/a.rs")),
        [("file", ATLAS, "a.rs", Relation::Edited)]
    );
}
