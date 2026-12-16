use crate::cursor::{discover, models, parse, proto};
use crate::{Chat, IndexOptions, NormalizedMessage, provider::Provider};
use prost::Message;
use rusqlite::{Connection, params};
use serde::Deserialize;
use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Fixture {
    metadata_hex: String,
    blobs: Vec<Blob>,
}
#[derive(Deserialize)]
struct Blob {
    id: String,
    hex: String,
}

pub fn fixture(path: &Path) -> Connection {
    let fixture: Fixture = serde_json::from_str(include_str!(
        "../../../../fixtures/cursor-agent-native-v1.json"
    ))
    .unwrap();
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    let connection = Connection::open(path).unwrap();
    connection.execute_batch("PRAGMA journal_mode=WAL; PRAGMA user_version=1; CREATE TABLE meta(key TEXT PRIMARY KEY,value TEXT); CREATE TABLE blobs(id TEXT PRIMARY KEY,data BLOB);").unwrap();
    connection
        .execute("INSERT INTO meta VALUES('0',?1)", [fixture.metadata_hex])
        .unwrap();
    for blob in fixture.blobs {
        connection
            .execute(
                "INSERT INTO blobs VALUES(?1,?2)",
                params![blob.id, hex::decode(blob.hex).unwrap()],
            )
            .unwrap();
    }
    connection
}
pub fn path(root: &Path) -> PathBuf {
    root.join("chats/workspace/session/store.db")
}
pub fn options(path: &Path) -> IndexOptions {
    IndexOptions {
        providers: [(Provider::Cursor, vec![path.into()])].into(),
        since_days: None,
        reach: crate::discovery::Reach::Everything,
        roots_are_authoritative: true,
    }
}
pub fn parsed(path: &Path) -> Chat {
    parse(&discover(path).unwrap().remove(0).identity)
        .unwrap()
        .chat
        .unwrap()
}
pub fn metadata(connection: &Connection) -> models::Metadata {
    let value: String = connection
        .query_row("SELECT value FROM meta WHERE key='0'", [], |r| r.get(0))
        .unwrap();
    serde_json::from_slice(&hex::decode(value).unwrap()).unwrap()
}
pub fn put(connection: &Connection, bytes: &[u8]) -> Vec<u8> {
    let id = Sha256::digest(bytes).to_vec();
    connection
        .execute(
            "INSERT OR REPLACE INTO blobs VALUES(?1,?2)",
            params![hex::encode(&id), bytes],
        )
        .unwrap();
    id
}
pub fn root(connection: &Connection) -> proto::Root {
    let id = metadata(connection).latest_root_blob_id;
    let bytes: Vec<u8> = connection
        .query_row("SELECT data FROM blobs WHERE id=?1", [id], |r| r.get(0))
        .unwrap();
    proto::Root::decode(bytes.as_slice()).unwrap()
}
pub fn checkpoint(connection: &Connection, root: &proto::Root) {
    let id = put(connection, &root.encode_to_vec());
    let mut meta = metadata(connection);
    meta.latest_root_blob_id = hex::encode(id);
    set_metadata(connection, &meta);
}
pub fn set_metadata(connection: &Connection, meta: &models::Metadata) {
    let value = hex::encode(serde_json::to_vec(meta).unwrap());
    connection
        .execute("UPDATE meta SET value=?1 WHERE key='0'", [value])
        .unwrap();
}
pub fn searchable(chat: &Chat) -> Vec<&NormalizedMessage> {
    chat.messages
        .inline()
        .iter()
        .filter(|m| !m.dialogue_text.as_deref().unwrap_or("").is_empty())
        .collect()
}
