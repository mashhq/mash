//! A synthetic Grok Build session, laid out as the agent host writes one:
//! `agent-host/sessions/<session>/session.sqlite` with `meta.json` beside it.
use crate::cursor::grok::models::{Manifest, Meta};
use crate::{Chat, cursor::grok, cursor::proto};
use prost::Message;
use rusqlite::{Connection, params};
use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};

pub const SESSION: &str = "0193c1de-7a55-7c3e-9a4f-2f6d1b0c8e11";
pub const CREATED_MS: i64 = 1_790_762_400_000;
pub const UPDATED_MS: i64 = 1_790_762_460_000;
pub const TITLE: &str = "Importer row loss";

/// The messages of the fixture session, in root order.
pub const MESSAGES: [&str; 6] = [
    r#"{"role":"system","content":"You are Grok Build."}"#,
    r#"{"role":"user","content":"<user_info>\nOS Version: linux\nCurrent working directory: /work/fallback\n</user_info>\nWhy does the importer drop rows?"}"#,
    r#"{"role":"assistant","id":"1","content":[{"type":"reasoning","text":"check the symbol filter"},{"type":"text","text":"Reading the importer."},{"type":"tool-call","toolCallId":"call-1","toolName":"read_file","args":{"path":"importer.rs"}}]}"#,
    r#"{"role":"tool","id":"2","content":[{"type":"tool-result","toolCallId":"call-1","toolName":"read_file","result":"fn import() {}"}]}"#,
    r#"{"role":"assistant","id":"3","content":"Rows without a gene symbol are skipped."}"#,
    r#"{"role":"user","content":"Earlier conversation summary.","providerOptions":{"cursor":{"isSummary":true}}}"#,
];

pub fn path(root: &Path) -> PathBuf {
    session_path(root, SESSION)
}

pub fn session_path(root: &Path, session: &str) -> PathBuf {
    root.join("agent-host/sessions")
        .join(session)
        .join("session.sqlite")
}

/// A session store holding [`MESSAGES`], with its sidecar.
pub fn fixture(path: &Path) -> Connection {
    session(path, SESSION)
}

pub fn session(path: &Path, session: &str) -> Connection {
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    let connection = Connection::open(path).unwrap();
    connection.execute_batch("PRAGMA journal_mode=WAL; CREATE TABLE ItemTable(key TEXT UNIQUE ON CONFLICT REPLACE,value BLOB); CREATE TABLE cursorDiskKV(key TEXT UNIQUE ON CONFLICT REPLACE,value BLOB);").unwrap();
    connection
        .execute(
            "INSERT INTO ItemTable VALUES('agentHost:turnModel',?1)",
            [r#"{"modelId":"grok-4.7"}"#],
        )
        .unwrap();
    let root = proto::Root {
        messages: MESSAGES
            .iter()
            .map(|message| put(&connection, message.as_bytes()))
            .collect(),
        // Present in real stores with a meaning this reader does not know.
        // The identity is of no stored blob: following it would fail.
        turns: vec![Sha256::digest(b"not a stored blob").to_vec()],
        workspaces: vec!["file:///work/importer".into()],
        ..Default::default()
    };
    set_manifest(
        &connection,
        &Manifest {
            session_id: session.into(),
            created_at_ms: CREATED_MS,
            latest_root_blob_id_hex: None,
        },
    );
    checkpoint(&connection, &root);
    set_meta(
        path,
        &Meta {
            session_id: Some(session.into()),
            title: Some(TITLE.into()),
            updated_at_ms: Some(UPDATED_MS),
            workspace_paths: Some(vec!["/work/sidecar".into()]),
        },
    );
    connection
}

/// Store `bytes` under their digest, as the host does.
pub fn put(connection: &Connection, bytes: &[u8]) -> Vec<u8> {
    let id = Sha256::digest(bytes).to_vec();
    connection
        .execute(
            "INSERT OR REPLACE INTO cursorDiskKV VALUES(?1,?2)",
            params![blob_key(&id), bytes],
        )
        .unwrap();
    id
}

pub fn blob_key(id: &[u8]) -> String {
    format!("agentKv:blob:{}", hex::encode(id))
}

pub fn manifest(connection: &Connection) -> Manifest {
    let value: Vec<u8> = connection
        .query_row(
            "SELECT value FROM ItemTable WHERE key='agentHost:sessionManifest'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    serde_json::from_slice(&value).unwrap()
}

pub fn set_manifest(connection: &Connection, manifest: &Manifest) {
    connection
        .execute(
            "INSERT OR REPLACE INTO ItemTable VALUES('agentHost:sessionManifest',?1)",
            [serde_json::to_vec(manifest).unwrap()],
        )
        .unwrap();
}

/// Make `root` the session's latest. Fields the reader does not interpret
/// follow it, as real roots carry them.
pub fn checkpoint(connection: &Connection, root: &proto::Root) {
    let mut bytes = root.encode_to_vec();
    // Field 5 as a varint and field 22 as a two-byte record.
    bytes.extend([0x28, 0x01, 0xb2, 0x01, 0x02, 0x08, 0x01]);
    let mut manifest = manifest(connection);
    manifest.latest_root_blob_id_hex = Some(hex::encode(put(connection, &bytes)));
    set_manifest(connection, &manifest);
}

pub fn root(connection: &Connection) -> proto::Root {
    let id = hex::decode(manifest(connection).latest_root_blob_id_hex.unwrap()).unwrap();
    let bytes: Vec<u8> = connection
        .query_row(
            "SELECT value FROM cursorDiskKV WHERE key=?1",
            [blob_key(&id)],
            |r| r.get(0),
        )
        .unwrap();
    proto::Root::decode(bytes.as_slice()).unwrap()
}

pub fn meta_path(path: &Path) -> PathBuf {
    path.with_file_name(Meta::FILE)
}

pub fn set_meta(path: &Path, meta: &Meta) {
    std::fs::write(meta_path(path), serde_json::to_vec(meta).unwrap()).unwrap();
}

pub fn parsed(path: &Path) -> Chat {
    grok::parse(&grok::discover(path).unwrap().remove(0).identity)
        .unwrap()
        .chat
        .unwrap()
}
