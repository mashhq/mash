use super::*;
use crate::{silver::index, storage::Storage};
use rusqlite::params;

mod failures;
mod retrieval;

use mash_silver::test_support::cursor::*;

/// Found on macOS: one agent ID existed under two workspace folders with
/// different histories, and only one copy was kept.
#[test]
fn the_same_agent_under_two_workspace_folders_is_two_chats() {
    let dir = tempfile::tempdir().unwrap();
    let first = dir.path().join("chats/one/session/store.db");
    let second = dir.path().join("chats/two/session/store.db");
    fixture(&first);
    fixture(&second);
    let (first, second) = (parsed(&first), parsed(&second));
    assert_ne!(first.id, second.id);
    assert_ne!(
        first.messages.inline()[0].id,
        second.messages.inline()[0].id
    );
    let db = dir.path().join("index.sqlite3");
    let mut storage = Storage::open_writer(&db).unwrap();
    // An index written before the folder was part of the identity holds the
    // chat under its old ID; reading the store again replaces that chat.
    let mut legacy = first;
    legacy.id = "legacy-agent-chat".into();
    storage.replace_chat(&legacy).unwrap();
    index(&mut storage, &options(&dir.path().join("chats"))).unwrap();
    storage.commit_writer().unwrap();
    assert_eq!(storage.counts().unwrap().chats, 2);
}
