use super::*;
use crate::cursor::{Format, format};
use crate::test_support::grok::*;
use rusqlite::{Connection, params};

const REQUEST: &str = "Why does the importer drop rows?";
const PROMPT: &str = "<user_info>\nOS Version: linux\nCurrent working directory: /work/fallback\n</user_info>\nWhy does the importer drop rows?";
const READING: &str = "Reading the importer.";
const CALL: &str = "Tool: read_file\n{\"path\":\"importer.rs\"}";
const ANSWER: &str = "Rows without a gene symbol are skipped.";

fn ids(chat: &Chat) -> Vec<&str> {
    chat.messages
        .inline()
        .iter()
        .map(|m| m.id.as_str())
        .collect()
}

#[test]
fn a_session_manifest_tells_a_grok_store_from_the_cursor_ide_and_workspace_state() {
    let dir = tempfile::tempdir().unwrap();
    let grok = path(dir.path());
    drop(fixture(&grok));
    let ide = crate::test_support::cursor_ide::path(dir.path());
    drop(crate::test_support::cursor_ide::fixture(&ide));
    let workspace = dir
        .path()
        .join("workspaceStorage/settings-only/state.vscdb");
    std::fs::create_dir_all(workspace.parent().unwrap()).unwrap();
    Connection::open(&workspace)
        .unwrap()
        .execute_batch("CREATE TABLE ItemTable(key TEXT UNIQUE ON CONFLICT REPLACE,value BLOB);")
        .unwrap();
    assert_eq!(format(&grok).unwrap(), Format::Grok);
    assert_eq!(format(&ide).unwrap(), Format::Ide);
    assert_eq!(format(&workspace).unwrap(), Format::WorkspaceState);
    // The Cursor provider leaves the store to this one, which reads no other.
    let source = discover(&grok).unwrap().remove(0);
    assert!(crate::cursor::discover(&grok).unwrap().is_empty());
    assert!(crate::cursor::parse(&source.identity).is_err());
    assert_eq!(crate::cursor::discover(&ide).unwrap().len(), 1);
    assert!(discover(&ide).unwrap().is_empty());
    assert!(discover(&workspace).unwrap().is_empty());
}

#[test]
fn every_session_store_beneath_the_agent_host_or_its_sessions_folder_is_found() {
    let dir = tempfile::tempdir().unwrap();
    let other = "0193c1de-7a55-7c3e-9a4f-000000000002";
    drop(fixture(&path(dir.path())));
    drop(session(&session_path(dir.path(), other), other));
    // Prompt-only history beside the agent host is not a session store.
    let prompts = dir.path().join("sessions/prompts.jsonl");
    std::fs::create_dir_all(prompts.parent().unwrap()).unwrap();
    std::fs::write(&prompts, "{}\n").unwrap();
    for root in ["", "agent-host", "agent-host/sessions"] {
        let sources = crate::discovered_sources(Provider::Grok, &[dir.path().join(root)]);
        let mut sessions: Vec<_> = sources
            .iter()
            .map(|source| source.identity.session.as_deref().unwrap())
            .collect();
        sessions.sort_unstable();
        assert_eq!(sessions, [other, SESSION], "{root}");
        for source in &sources {
            // A new title in the sidecar is a change to the session.
            assert_eq!(
                source.dependencies,
                [Dependency::Optional(meta_path(&source.identity.path))]
            );
            source.stamp().unwrap();
        }
    }
    let named = crate::discovered_sources(Provider::Grok, &[path(dir.path())]);
    assert_eq!(named[0].identity.session.as_deref(), Some(SESSION));
    assert!(crate::discovered_sources(Provider::Cursor, &[dir.path().into()]).is_empty());
}

#[test]
fn messages_are_read_in_root_order_and_attributed_to_grok() {
    let dir = tempfile::tempdir().unwrap();
    let path = path(dir.path());
    let _connection = fixture(&path);
    let chat = parsed(&path);
    assert_eq!(chat.provider, Provider::Grok);
    assert_eq!(
        chat.id,
        crate::parsers::stable_id("session", &["grok", SESSION])
    );
    assert_eq!(chat.title.as_deref(), Some(TITLE));
    assert_eq!(chat.created_at, Some(CREATED_MS));
    assert_eq!(chat.updated_at, Some(UPDATED_MS));
    assert_eq!(chat.project.as_deref(), Some("/work/importer"));
    assert_eq!(chat.repository, None);
    let messages = chat.messages.inline();
    let read: Vec<_> = messages
        .iter()
        .map(|m| {
            (
                m.role.as_str(),
                m.content.as_str(),
                m.dialogue_text.as_deref().unwrap(),
            )
        })
        .collect();
    // The root's turn field names no stored blob and is not followed. The
    // provider-marked summary stays as context only.
    assert_eq!(
        read,
        [
            ("system", "You are Grok Build.", ""),
            ("user", PROMPT, REQUEST),
            ("assistant", "[Thinking] check the symbol filter", ""),
            ("assistant", READING, READING),
            ("assistant", CALL, ""),
            ("tool", "fn import() {}", ""),
            ("assistant", ANSWER, ANSWER),
            ("user", "Earlier conversation summary.", ""),
        ]
    );
    let call = &messages[4].tools.tool_calls[0];
    assert_eq!(call.name.as_deref(), Some("read_file"));
    assert_eq!(call.call_id.as_deref(), Some("call-1"));
    assert_eq!(
        messages[5].tools.tool_results[0].call_id.as_deref(),
        Some("call-1")
    );
    assert!(
        messages
            .iter()
            .all(|m| m.created_at.is_none() && m.tools.validate().is_ok())
    );
    let turn = crate::parsers::stable_id("turn", &["system", "You are Grok Build."]);
    assert_eq!(
        messages[0].id,
        crate::parsers::stable_id("message", &["grok", SESSION, &turn, "0"])
    );
    assert_eq!(ids(&parsed(&path)), ids(&chat));
}

#[test]
fn a_session_without_its_sidecar_takes_its_title_and_folder_from_what_it_holds() {
    let dir = tempfile::tempdir().unwrap();
    let path = path(dir.path());
    let connection = fixture(&path);
    let mut root = root(&connection);
    root.workspaces.clear();
    checkpoint(&connection, &root);
    assert_eq!(parsed(&path).project.as_deref(), Some("/work/sidecar"));
    // A sidecar about another session says nothing of this one.
    set_meta(
        &path,
        &models::Meta {
            session_id: Some("another-session".into()),
            title: Some("Another chat".into()),
            ..Default::default()
        },
    );
    assert_eq!(parsed(&path).title.as_deref(), Some(REQUEST));
    std::fs::write(meta_path(&path), "{").unwrap();
    assert_eq!(parsed(&path).title.as_deref(), Some(REQUEST));
    std::fs::remove_file(meta_path(&path)).unwrap();
    let chat = parsed(&path);
    assert_eq!(chat.title.as_deref(), Some(REQUEST));
    assert_eq!(chat.project.as_deref(), Some("/work/fallback"));
    // The store's last write stands in for the host's record of the update.
    assert_ne!(chat.updated_at, Some(UPDATED_MS));
    assert!(chat.updated_at >= chat.created_at);
    assert_eq!(chat.messages.len(), 8);
}

#[test]
fn a_session_with_no_messages_or_no_root_is_an_empty_chat() {
    let dir = tempfile::tempdir().unwrap();
    let path = path(dir.path());
    let connection = fixture(&path);
    checkpoint(&connection, &proto::Root::default());
    let chat = parsed(&path);
    assert!(chat.messages.is_empty());
    assert_eq!(chat.provider, Provider::Grok);
    assert_eq!(chat.title.as_deref(), Some(TITLE));
    let mut manifest = manifest(&connection);
    for absent in [None, Some(String::new())] {
        manifest.latest_root_blob_id_hex = absent;
        set_manifest(&connection, &manifest);
        assert!(parsed(&path).messages.is_empty());
    }
}

#[test]
fn a_blob_that_fails_its_digest_or_is_missing_rejects_the_session() {
    let dir = tempfile::tempdir().unwrap();
    let path = path(dir.path());
    let connection = fixture(&path);
    let source = discover(&path).unwrap().remove(0);
    let key = blob_key(&root(&connection).messages[1]);
    let message = |source: &HistorySource| parse(&source.identity).err().unwrap().error.message;
    connection
        .execute(
            "UPDATE cursorDiskKV SET value=?2 WHERE key=?1",
            params![key, br#"{"role":"user","content":"tampered"}"#.to_vec()],
        )
        .unwrap();
    assert!(message(&source).contains("digest mismatch"));
    connection
        .execute("DELETE FROM cursorDiskKV WHERE key=?1", [&key])
        .unwrap();
    assert!(message(&source).contains("missing or oversized"));
    let mut manifest = manifest(&connection);
    manifest.session_id = "another-session".into();
    set_manifest(&connection, &manifest);
    assert!(message(&source).contains("identities disagree"));
}
