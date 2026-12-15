use crate::{Chat, IndexOptions, NormalizedMessage, provider::Provider};
use rusqlite::{Connection, params};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use std::path::{Path, PathBuf};

#[derive(Deserialize)]
struct Fixture {
    rows: Vec<Row>,
    #[serde(rename = "expectedBubbleIds")]
    expected_bubble_ids: Vec<String>,
}
#[derive(Deserialize)]
struct Row {
    key: String,
    value: String,
}

pub fn fixture(path: &Path) -> Connection {
    let fixture: Fixture = serde_json::from_str(include_str!(
        "../../../../fixtures/cursor-ide-native-v18.json"
    ))
    .unwrap();
    assert_eq!(fixture.expected_bubble_ids.len(), 6);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    let connection = Connection::open(path).unwrap();
    connection.execute_batch("PRAGMA user_version=1; PRAGMA journal_mode=WAL; CREATE TABLE ItemTable(key TEXT UNIQUE ON CONFLICT REPLACE,value BLOB); CREATE TABLE cursorDiskKV(key TEXT UNIQUE ON CONFLICT REPLACE,value BLOB);").unwrap();
    for row in fixture.rows {
        connection
            .execute(
                "INSERT INTO cursorDiskKV VALUES(?1,?2)",
                params![row.key, row.value],
            )
            .unwrap();
    }
    connection
}
pub fn path(root: &Path) -> PathBuf {
    root.join("User/globalStorage/state.vscdb")
}
pub fn root_key() -> &'static str {
    "composerData:fixture-ide-session"
}
pub fn bubble_key(id: &str) -> String {
    format!("bubbleId:fixture-ide-session:{id}")
}
pub fn read<T: DeserializeOwned>(connection: &Connection, key: &str) -> T {
    let value: String = connection
        .query_row("SELECT value FROM cursorDiskKV WHERE key=?1", [key], |r| {
            r.get(0)
        })
        .unwrap();
    serde_json::from_str(&value).unwrap()
}
pub fn write<T: Serialize>(connection: &Connection, key: &str, value: &T) {
    connection
        .execute(
            "INSERT OR REPLACE INTO cursorDiskKV VALUES(?1,?2)",
            params![key, serde_json::to_string(value).unwrap()],
        )
        .unwrap();
}
pub fn parsed(path: &Path) -> Chat {
    crate::cursor::parse(&crate::cursor::discover(path).unwrap().remove(0).identity)
        .unwrap()
        .chat
        .unwrap()
}
pub fn options(path: &Path) -> IndexOptions {
    IndexOptions {
        providers: [(Provider::Cursor, vec![path.into()])].into(),
        since_days: None,
        reach: crate::discovery::Reach::Everything,
        roots_are_authoritative: true,
    }
}
pub fn searchable(chat: &Chat) -> Vec<&NormalizedMessage> {
    chat.messages
        .inline()
        .iter()
        .filter(|m| !m.dialogue_text.as_deref().unwrap_or_default().is_empty())
        .collect()
}
