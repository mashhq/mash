//! The agent host's JSON records. Fields this reader does not use are skipped.
use serde::{Deserialize, Serialize};
use std::path::Path;

/// `ItemTable`'s `agentHost:sessionManifest`.
#[derive(Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Manifest {
    pub session_id: String,
    pub created_at_ms: i64,
    /// Absent or empty until the session has a root.
    #[serde(default)]
    pub latest_root_blob_id_hex: Option<String>,
}

/// The `meta.json` beside a session store. It is the only place the title is
/// kept, and the host rewrites it without touching the store.
#[derive(Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Meta {
    pub session_id: Option<String>,
    pub title: Option<String>,
    pub updated_at_ms: Option<i64>,
    pub workspace_paths: Option<Vec<String>>,
}

impl Meta {
    pub const FILE: &'static str = "meta.json";

    /// The sidecar of the store at `path`, when it is present, readable and
    /// about `session`. A session is read without one.
    pub fn beside(path: &Path, session: &str) -> Option<Self> {
        let path = path.with_file_name(Self::FILE);
        if std::fs::metadata(&path).ok()?.len() > 1024 * 1024 {
            return None;
        }
        let meta: Self = serde_json::from_slice(&std::fs::read(path).ok()?).ok()?;
        meta.session_id
            .as_deref()
            .is_none_or(|id| id == session)
            .then_some(meta)
    }
}
