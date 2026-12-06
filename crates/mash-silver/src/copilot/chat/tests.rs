use super::*;
use crate::discovery::discover_history_files;
use crate::test_support::copilot_chat::*;
use serde_json::json;
use std::io::Write;

mod appended;
mod legacy;
mod metadata;
mod parts;

#[test]
fn catalog_snapshot_projects_prose_and_keeps_cli_identity_distinct() {
    for global in [false, true] {
        let f = Fixture::new(global);
        f.write("json", &session().to_string());
        // An orphaned transcript and a non-local catalog entry are not sources.
        std::fs::write(f.chats.join("orphan.json"), session().to_string()).unwrap();
        f.catalog(&json!({"chat-session":{"sessionId":"chat-session","title":"Catalog title","lastMessageDate":1000},
            "copilotcli:/external":{"sessionId":"external","title":"CLI bridge","lastMessageDate":1000,"isExternal":true}}));
        let before = std::fs::read(f.chats.join("chat-session.json")).unwrap();
        let chat = f.parse().unwrap();
        assert_eq!(chat.project.as_deref(), Some("/work/cbioportal"));
        assert_eq!(
            chat.repository.as_deref(),
            Some("https://github.com/cBioPortal/cbioportal")
        );
        assert_eq!(chat.title.as_deref(), Some("Native Chat"));
        let rows = chat.messages.inline();
        assert_eq!(rows.len(), 6);
        assert_eq!(
            rows[1].content,
            "Validate mutation metadata before importing."
        );
        assert_eq!(
            rows[1].dialogue_text.as_deref(),
            Some("Validate mutation metadata before importing.")
        );
        // Everything else the response holds is kept as context beside it.
        assert!(
            rows[2..]
                .iter()
                .all(|r| r.dialogue_text.as_deref() == Some(""))
        );
        assert_eq!(
            rows[2].content,
            "[Thinking] privatefirstthought\nprivatesecondthought"
        );
        assert!(rows[3].content.contains("privatetoolmarker"));
        assert!(rows[3].content.contains("privateoutputmarker"));
        assert!(rows[4].content.contains("privateresultmarker"));
        assert_eq!(rows[5].content, "privatefuturemarker");
        assert_ne!(
            chat.id,
            crate::parsers::stable_id("session", &["copilot", "chat-session"])
        );
        assert_eq!(
            std::fs::read(f.chats.join("chat-session.json")).unwrap(),
            before
        );
        assert_eq!(f.sources().unwrap().len(), 1);
    }
}

#[test]
fn logs_replay_edits_appends_truncation_and_typed_deletions() {
    let f = Fixture::new(false);
    f.write("json", &session().to_string());
    let snapshot_source = f.sources().unwrap().remove(0);
    let original = f.parse().unwrap();
    f.write("jsonl", &log(&[
        json!({"kind":0,"v":session()}),
        json!({"kind":1,"k":["requests",0,"message","text"],"v":"Fix cBioPortal structural variants"}),
        json!({"kind":1,"k":["requests",0,"response",0],"v":{"value":"Updated structural variant answer"}}),
        json!({"kind":2,"k":["requests",0,"response"],"v":[{"value":"Additional answer"}]}),
        json!({"kind":2,"k":["requests"],"v":[request("discarded","discarded marker")]}),
        json!({"kind":2,"k":["requests"],"i":1,"v":[request("surviving","surviving question")]}),
        json!({"kind":1,"k":["requests",1,"hiddenFromTranscript"],"v":true}),
        json!({"kind":3,"k":["requests",1,"hiddenFromTranscript"]}),
        json!({"kind":3,"k":["customTitle"]}),
        json!({"kind":1,"k":["inputState","inputText"],"v":"privateunsentdraft"}),
    ]));
    assert!(
        parse(&snapshot_source).is_err(),
        "changed storage selection must retry"
    );
    assert!(snapshot_source.stamp().is_ok());
    let result = f.parse().unwrap();
    assert_eq!(result.id, original.id);
    assert_eq!(result.source.key(), original.source.key());
    let rows = result.messages.inline();
    assert_eq!(rows.len(), 13);
    assert_eq!(
        rows[0].id,
        original.messages.inline()[0].id,
        "edits retain identity"
    );
    assert_eq!(rows[0].content, "Fix cBioPortal structural variants");
    assert_eq!(rows[1].id, original.messages.inline()[1].id);
    assert_eq!(
        rows[1].dialogue_text.as_deref(),
        Some("Updated structural variant answer")
    );
    // Text appended after the tool call is a later passage of the same reply.
    assert_eq!(rows[6].dialogue_text.as_deref(), Some("Additional answer"));
    assert_eq!(rows[7].content, "surviving question");
    assert_eq!(result.title.as_deref(), Some("cBioPortal chat"));
    assert!(
        !rows
            .iter()
            .any(|r| r.content.contains("discarded") || r.content.contains("privateunsentdraft"))
    );
}

#[test]
fn malformed_logs_and_identity_changes_fail_instead_of_partial_replay() {
    let f = Fixture::new(false);
    for operations in [
        vec![json!({"kind":1,"k":["customTitle"],"v":"no initial state"})],
        vec![json!({"kind":0,"v":session()}), json!({"kind":99})],
        vec![
            json!({"kind":0,"v":session()}),
            json!({"kind":1,"k":["requests",90,"message"],"v":"bad"}),
        ],
        vec![
            json!({"kind":0,"v":session()}),
            json!({"kind":2,"k":["requests"],"i":90}),
        ],
        vec![
            json!({"kind":0,"v":session()}),
            json!({"kind":1,"k":["requests",0,"message"],"v":42}),
        ],
        vec![
            json!({"kind":0,"v":session()}),
            json!({"kind":1,"k":["version"],"v":99}),
        ],
        vec![
            json!({"kind":0,"v":session()}),
            json!({"kind":1,"k":["sessionId"],"v":"another-session"}),
        ],
        vec![
            json!({"kind":0,"v":session()}),
            json!({"kind":2,"k":["requests"],"v":[request("request-1","duplicate identity")]}),
        ],
    ] {
        f.write("jsonl", &log(&operations));
        assert!(
            f.parse().is_err(),
            "accepted invalid operations {operations:?}"
        );
    }
    f.catalog(&json!({"../escape":{"sessionId":"../escape","title":"bad","lastMessageDate":1000}}));
    assert!(f.sources().is_err());
    let roots = crate::watch_roots(&f.options());
    assert!(roots.contains(&f.db.parent().unwrap().to_path_buf()));
}

#[test]
fn old_snapshots_and_hidden_or_non_copilot_requests_preserve_context_only() {
    let f = Fixture::new(false);
    let mut snapshot = session();
    snapshot["version"] = json!(2);
    snapshot.as_object_mut().unwrap().remove("customTitle");
    snapshot["computedTitle"] = json!("Older native title");
    snapshot["workingDirectory"] = json!("file:///work/other%20project");
    snapshot["requests"][0]["message"] = json!("Older plain-string prompt");
    let mut hidden = request("hidden", "privatehiddenrequest");
    hidden["hiddenFromTranscript"] = json!(true);
    let mut automatic = request("automatic", "privateautomaticrequest");
    automatic["isSystemInitiated"] = json!(true);
    let mut other_agent = request("other-agent", "privatethirdpartyrequest");
    other_agent["agent"] = json!({"extensionId":{"value":"example.other-chat"}});
    snapshot["requests"]
        .as_array_mut()
        .unwrap()
        .extend([hidden, automatic, other_agent]);
    snapshot["pendingRequests"] = json!([{"request":request("unsent", "privateunsentrequest")}]);
    f.write("json", &snapshot.to_string());
    let chat = f.parse().unwrap();
    assert_eq!(chat.title.as_deref(), Some("Older native title"));
    assert_eq!(chat.project.as_deref(), Some("/work/other project"));
    let rows = chat.messages.inline();
    assert_eq!(rows.len(), 24);
    assert_eq!(rows[0].content, "Older plain-string prompt");
    // Dialogue is the first request's prompt and reply, and the reply to
    // the prompt the editor wrote itself.
    assert_eq!(
        rows.iter()
            .enumerate()
            .filter(|(_, r)| r.dialogue_text.as_deref() != Some(""))
            .map(|(index, _)| index)
            .collect::<Vec<_>>(),
        [0, 1, 13]
    );
    for hidden in [
        "privatehiddenrequest",
        "privateautomaticrequest",
        "privatethirdpartyrequest",
    ] {
        assert!(rows.iter().any(|r| r.content == hidden));
    }
    assert!(
        !rows
            .iter()
            .any(|r| r.content.contains("privateunsentrequest"))
    );
}

#[test]
fn one_provider_root_discovers_chat_and_cli_without_merging_sessions() {
    let f = Fixture::new(false);
    f.write("json", &session().to_string());
    let cli = f
        .dir
        .path()
        .join(".copilot/session-state/chat-session/events.jsonl");
    std::fs::create_dir_all(cli.parent().unwrap()).unwrap();
    std::fs::write(&cli, log(&[
        json!({"id":"start","parentId":null,"timestamp":"2026-10-01T10:00:00Z","type":"session.start","data":{"sessionId":"chat-session","version":1,"startTime":"2026-10-01T10:00:00Z"}}),
        json!({"id":"user","parentId":"start","timestamp":"2026-10-01T10:00:01Z","type":"user.message","data":{"content":"Copilot CLI importer question"}}),
    ])).unwrap();
    let sources = discover_history_files(Provider::Copilot, &[f.dir.path().into()], true)
        .unwrap()
        .sources;
    assert_eq!(sources.len(), 2);
    let chats: Vec<_> = sources
        .iter()
        .map(|s| crate::copilot::parse_source(s).unwrap().chat.unwrap())
        .collect();
    assert_ne!(chats[0].id, chats[1].id);
    assert_ne!(
        chats[0].messages.inline()[0].id,
        chats[1].messages.inline()[0].id
    );
    assert!(sources.iter().any(|s| s.identity.path == cli));
    assert!(sources.iter().any(|s| s.identity.path == f.db));
}
