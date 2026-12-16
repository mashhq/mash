use crate::{IndexOptions, codex_store::state_path, provider::Provider};
use rusqlite::Connection;
use std::path::{Path, PathBuf};

pub fn fixture(root: &Path) -> (PathBuf, Connection, Connection) {
    let path = root.join("thread_history_1.sqlite");
    let history = Connection::open(&path).unwrap();
    history.execute_batch("PRAGMA journal_mode=WAL; PRAGMA wal_autocheckpoint=0;
        CREATE TABLE thread_items(thread_id TEXT,turn_id TEXT,item_id TEXT,rollout_ordinal INTEGER,created_at_ms INTEGER,item_json TEXT);
        CREATE TABLE thread_realtime_items(thread_id TEXT,item_id TEXT,rollout_ordinal INTEGER,created_at_ms INTEGER,item_json TEXT);").unwrap();
    let state = Connection::open(state_path(&path)).unwrap();
    state.execute_batch("PRAGMA journal_mode=WAL; PRAGMA wal_autocheckpoint=0;
        CREATE TABLE threads(id TEXT PRIMARY KEY,title TEXT,cwd TEXT,git_origin_url TEXT,
        created_at INTEGER,updated_at INTEGER,created_at_ms INTEGER,updated_at_ms INTEGER,rollout_path TEXT,history_mode TEXT);").unwrap();
    state.execute("INSERT INTO threads VALUES('alpha','SQLite history','/repo','https://example.test/repo',1,2,1000,2000,?1,'paginated')",
        [root.join("rollout.jsonl").to_str().unwrap()]).unwrap();
    for (ordinal, value) in [
        serde_json::json!({"type":"userMessage","id":"u","content":[{"type":"text","text":"visiblequartz"}]}),
        serde_json::json!({"type":"agentMessage","id":"a","text":"visibleamber"}),
        serde_json::json!({"type":"reasoning","id":"r","summary":["hiddenreasoning"],"content":[]}),
        serde_json::json!({"type":"mcpToolCall","id":"t","server":"mash","tool":"view","status":"completed","arguments":{"id":"example"},"result":{"content":[{"type":"text","text":"hiddentool"}]}}),
    ].into_iter().enumerate() {
        history.execute("INSERT INTO thread_items VALUES('alpha','turn',?1,?2,2000,?3)",
            rusqlite::params![value["id"].as_str().unwrap(),i64::try_from(ordinal).unwrap(),serde_json::to_string(&value).unwrap()]).unwrap();
    }
    (path, history, state)
}

pub fn options(path: &Path) -> IndexOptions {
    IndexOptions {
        providers: [(Provider::Codex, vec![path.into()])].into(),
        roots_are_authoritative: true,
        since_days: None,
        reach: crate::discovery::Reach::Everything,
    }
}
