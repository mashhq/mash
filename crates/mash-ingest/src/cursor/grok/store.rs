//! A bounded read-only snapshot of one Grok Build session store.
use super::{invalid, models::Manifest};
use crate::{AppError, cursor::proto, records, sqlite_source};
use prost::Message;
use rusqlite::Connection;
use sha2::{Digest, Sha256};
use std::path::Path;

pub const MANIFEST_KEY: &str = "agentHost:sessionManifest";

pub struct Store {
    connection: Connection,
    remaining: usize,
    reads: usize,
}

impl Store {
    pub fn open(path: &Path) -> Result<Self, AppError> {
        Ok(Self {
            connection: sqlite_source::open(path)?,
            remaining: 64 * 1024 * 1024,
            reads: 0,
        })
    }

    pub fn manifest(&self) -> Result<Manifest, AppError> {
        let bytes: Vec<u8> = self
            .connection
            .query_row(
                "SELECT CASE WHEN length(CAST(value AS BLOB))<=1048576 THEN CAST(value AS BLOB) END FROM ItemTable WHERE key=?1",
                [MANIFEST_KEY],
                |r| r.get(0),
            )
            .map_err(|_| invalid("missing or oversized session manifest"))?;
        let manifest: Manifest = records::decode(&bytes)?;
        if manifest.session_id.trim().is_empty() || manifest.created_at_ms < 0 {
            return Err(invalid("invalid session identity or timestamp"));
        }
        Ok(manifest)
    }

    /// A blob is stored under the SHA-256 of its bytes, which is checked.
    pub fn blob(&mut self, id: &[u8]) -> Result<Vec<u8>, AppError> {
        if id.len() != 32 || self.reads == 65_536 {
            return Err(invalid("invalid blob identity or too many reachable blobs"));
        }
        self.reads += 1;
        let key = format!("agentKv:blob:{}", hex::encode(id));
        let data: Vec<u8> = self
            .connection
            .query_row(
                "SELECT CASE WHEN length(CAST(value AS BLOB))<=8388608 THEN CAST(value AS BLOB) END FROM cursorDiskKV WHERE key=?1",
                [&key],
                |r| r.get(0),
            )
            .map_err(|_| invalid("missing or oversized reachable blob"))?;
        self.remaining = self
            .remaining
            .checked_sub(data.len())
            .ok_or_else(|| invalid("reachable history exceeds the 64 MiB read budget"))?;
        if Sha256::digest(&data).as_slice() != id {
            return Err(invalid("reachable blob digest mismatch"));
        }
        Ok(data)
    }

    /// The session's root, in the Cursor Agent layout. Its fields are counted
    /// before prost allocates their containers.
    pub fn root(&mut self, id: &[u8]) -> Result<proto::Root, AppError> {
        let bytes = self.blob(id)?;
        crate::cursor::store::inspect(&bytes, &[21], &mut 65_536)
            .map_err(|_| invalid("invalid root or protobuf field limit exceeded"))?;
        proto::Root::decode(bytes.as_slice()).map_err(|_| invalid("invalid root protobuf"))
    }
}

/// Whether an open store holds the agent host's session manifest. A store
/// whose `ItemTable` cannot answer is not a Grok Build store.
pub fn has_manifest(connection: &Connection) -> bool {
    connection
        .query_row(
            "SELECT EXISTS(SELECT 1 FROM ItemTable WHERE key=?1)",
            [MANIFEST_KEY],
            |r| r.get(0),
        )
        .unwrap_or(false)
}
