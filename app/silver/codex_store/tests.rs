use super::*;
use crate::silver::index;
use crate::storage::Storage;

use mash_silver::test_support::codex_store::{fixture, options};

#[test]
fn codex_paginated_large_file_change_preserves_tool_context_and_dialogue() {
    let directory = tempfile::tempdir().unwrap();
    let (path, history, _state) = fixture(directory.path());
    let diff = "largepatchcanary\n".repeat(600_000);
    let item = serde_json::json!({
        "id":"patch", "type":"fileChange", "status":"completed",
        "changes":[{"path":"example.rs", "diff":diff}]
    });
    let encoded = serde_json::to_string(&item).unwrap();
    assert!(encoded.len() > super::super::MAX_RECORD_BYTES);
    history
        .execute(
            "INSERT INTO thread_items VALUES('alpha','turn','patch',4,2000,?1)",
            [encoded],
        )
        .unwrap();
    let mut storage = Storage::open_writer(&directory.path().join("index.sqlite3")).unwrap();
    index(&mut storage, &options(&path)).unwrap();
    storage.commit_writer().unwrap();
    assert_eq!(storage.counts().unwrap().messages, 5);
    assert_eq!(
        crate::storage::test_support::projections_with_text(&storage, "visiblequartz", None).len(),
        1
    );
    assert!(
        crate::storage::test_support::projections_with_text(&storage, "largepatchcanary", None)
            .is_empty()
    );
    let source = sources(vec![HistorySource::file(&path)]).unwrap().remove(0);
    let parsed = parse(&source.identity).unwrap().chat.unwrap();
    assert!(matches!(
        parsed.messages,
        super::super::messages::Messages::Staged(_)
    ));
    let message = parsed.messages.rows().unwrap().nth(4).unwrap().unwrap();
    let retained: serde_json::Value = serde_json::from_str(&message.content).unwrap();
    assert_eq!(retained["changes"][0]["diff"], diff);
}

#[test]
fn codex_paginated_replaces_jsonl_mirror_without_purging_same_native_chat() {
    let directory = tempfile::tempdir().unwrap();
    let (_path, _history, _state) = fixture(directory.path());
    let mirror = directory.path().join("rollout.jsonl");
    std::fs::write(&mirror,concat!(
        "{\"type\":\"session_meta\",\"payload\":{\"id\":\"alpha\",\"cwd\":\"/repo\"}}\n",
        "{\"type\":\"response_item\",\"payload\":{\"type\":\"message\",\"role\":\"user\",\"content\":[{\"type\":\"input_text\",\"text\":\"legacyzircon\"}]}}\n"
    )).unwrap();
    let database = directory.path().join("index.sqlite3");
    let mut writer = Storage::open_writer(&database).unwrap();
    index(&mut writer, &options(&mirror)).unwrap();
    writer.commit_writer().unwrap();
    assert_eq!(writer.counts().unwrap().chats, 1);
    drop(writer);
    let mut writer = Storage::open_writer(&database).unwrap();
    index(&mut writer, &options(directory.path())).unwrap();
    writer.commit_writer().unwrap();
    assert_eq!(writer.counts().unwrap().chats, 1);
    assert_eq!(
        crate::storage::test_support::projections_with_text(
            &writer,
            "visiblequartz",
            Some(Provider::Codex)
        )
        .len(),
        1
    );
    assert_eq!(
        crate::storage::test_support::projections_with_text(
            &writer,
            "legacyzircon",
            Some(Provider::Codex)
        )
        .len(),
        0
    );
}

#[test]
fn codex_paginated_index_refresh_and_rejection_keep_committed_history() {
    let directory = tempfile::tempdir().unwrap();
    let (path, history, _state) = fixture(directory.path());
    let database = directory.path().join("index.sqlite3");
    let mut writer = Storage::open_writer(&database).unwrap();
    index(&mut writer, &options(&path)).unwrap();
    writer.commit_writer().unwrap();
    assert_eq!(writer.counts().unwrap().chats, 1);
    assert_eq!(
        crate::storage::test_support::projections_with_text(
            &writer,
            "visiblequartz",
            Some(Provider::Codex)
        )
        .len(),
        1
    );
    assert!(
        crate::storage::test_support::projections_with_text(
            &writer,
            "hiddenreasoning",
            Some(Provider::Codex)
        )
        .is_empty()
    );
    drop(writer);
    let mut writer = Storage::open_writer(&database).unwrap();
    assert_eq!(
        index(&mut writer, &options(&path))
            .unwrap()
            .checkpoint_skipped_sources,
        1
    );
    writer.commit_writer().unwrap();
    drop(writer);
    history
        .execute(
            "UPDATE thread_items SET item_json='{}' WHERE item_id='u'",
            [],
        )
        .unwrap();
    let mut writer = Storage::open_writer(&database).unwrap();
    assert!(index(&mut writer, &options(&path)).is_err());
    drop(writer);
    let writer = Storage::open_writer(&database).unwrap();
    assert_eq!(
        crate::storage::test_support::projections_with_text(
            &writer,
            "visiblequartz",
            Some(Provider::Codex)
        )
        .len(),
        1
    );
}

fn has_text(writer: &Storage, text: &str) -> bool {
    !crate::storage::test_support::projections_with_text(writer, text, Some(Provider::Codex))
        .is_empty()
}

/// One pass over the store; returns how many threads its checkpoints skipped.
fn pass(database: &Path, path: &Path) -> u64 {
    let mut writer = Storage::open_writer(database).unwrap();
    let skipped = index(&mut writer, &options(path))
        .unwrap()
        .checkpoint_skipped_sources;
    writer.commit_writer().unwrap();
    skipped
}

#[test]
fn codex_paginated_thread_is_reread_only_when_its_own_rows_or_metadata_change() {
    let directory = tempfile::tempdir().unwrap();
    let (path, history, state) = fixture(directory.path());
    // Current Codex stores give every rewritten item a new update ordinal.
    history
        .execute_batch(
            "ALTER TABLE thread_items ADD COLUMN updated_at_ordinal INTEGER NOT NULL DEFAULT 0;
             UPDATE thread_items SET updated_at_ordinal=rollout_ordinal;",
        )
        .unwrap();
    let message = |id: &str, text: &str| {
        serde_json::to_string(&serde_json::json!({"type":"agentMessage","id":id,"text":text}))
            .unwrap()
    };
    state
        .execute(
            "INSERT INTO threads VALUES('beta','Second','/repo',NULL,1,2,1000,2000,?1,'paginated')",
            [directory.path().join("beta.jsonl").to_str().unwrap()],
        )
        .unwrap();
    history
        .execute(
            "INSERT INTO thread_items VALUES('beta','turn','b1',0,2000,?1,0)",
            [message("b1", "betagarnet")],
        )
        .unwrap();
    let database = directory.path().join("index.sqlite3");
    assert_eq!(pass(&database, &path), 0);
    assert_eq!(pass(&database, &path), 2);

    // A write to one thread changes the store's files; the other thread's
    // checkpoint still holds.
    history
        .execute(
            "INSERT INTO thread_items VALUES('beta','turn','b2',1,2000,?1,1)",
            [message("b2", "betaopal")],
        )
        .unwrap();
    assert_eq!(pass(&database, &path), 1);
    assert!(has_text(
        &Storage::open_writer(&database).unwrap(),
        "betaopal"
    ));
    assert_eq!(pass(&database, &path), 2);

    // An item rewritten to the same length is seen through its update ordinal.
    history
        .execute(
            "UPDATE thread_items SET item_json=?1,updated_at_ordinal=9 WHERE item_id='a'",
            [message("a", "visiblejaspr")],
        )
        .unwrap();
    assert_eq!(pass(&database, &path), 1);
    let writer = Storage::open_writer(&database).unwrap();
    assert!(has_text(&writer, "visiblejaspr"));
    assert!(!has_text(&writer, "visibleamber"));
    drop(writer);

    // A requested re-read ignores the checkpoints once, then they hold again.
    let mut writer = Storage::open_writer(&database).unwrap();
    writer.reread_sources([Provider::Codex], None).unwrap();
    writer.commit_writer().unwrap();
    assert_eq!(pass(&database, &path), 0);
    assert_eq!(pass(&database, &path), 2);

    // The metadata row beside the thread is part of what was read.
    state
        .execute("UPDATE threads SET title='Renamed' WHERE id='beta'", [])
        .unwrap();
    assert_eq!(pass(&database, &path), 1);
    assert_eq!(pass(&database, &path), 2);
}

#[test]
fn codex_paginated_store_without_update_ordinals_rereads_every_thread_on_any_write() {
    let directory = tempfile::tempdir().unwrap();
    let (path, history, state) = fixture(directory.path());
    state
        .execute(
            "INSERT INTO threads VALUES('beta','Second','/repo',NULL,1,2,1000,2000,?1,'paginated')",
            [directory.path().join("beta.jsonl").to_str().unwrap()],
        )
        .unwrap();
    let item = serde_json::json!({"type":"agentMessage","id":"b1","text":"betagarnet"});
    history
        .execute(
            "INSERT INTO thread_items VALUES('beta','turn','b1',0,2000,?1)",
            [serde_json::to_string(&item).unwrap()],
        )
        .unwrap();
    let database = directory.path().join("index.sqlite3");
    assert_eq!(pass(&database, &path), 0);
    assert_eq!(pass(&database, &path), 2);
    // Nothing in an older store says which thread a rewrite touched.
    history
        .execute(
            "UPDATE thread_items SET created_at_ms=2001 WHERE item_id='b1'",
            [],
        )
        .unwrap();
    assert_eq!(pass(&database, &path), 0);
}
