//! Portable canonical history. Credentials and derived search data are excluded.
use serde::{Deserialize, Serialize};

/// 2: chats carry their main checkout, and the archive carries the group's
/// projects and project aliases that name its addresses and its folders.
/// 3: optional agent-chat delivery and per-message source facts.
pub const FORMAT_VERSION: u32 = 3;
/// The total archive size every participant in the transfer accepts: the
/// exporting writer, the importing reader, and both transports. It is a
/// guard against unbounded archives, sized for the canonical corpus, whose
/// archive measured about 11.6 GB in December 2026 and grows with it. The
/// per-row limit (64 MiB in the history archive format) is separate.
pub const MAX_ARCHIVE_BYTES: u64 = 64 * 1024 * 1024 * 1024;
pub const DEADLINE_SECONDS: u64 = 30 * 60;

#[derive(Debug, Clone, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Manifest {
    pub format_version: u32,
    pub digest: String,
    pub bytes: u64,
    pub chats: u64,
    pub messages: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Import {
    pub operation_id: String,
    pub digest: String,
}

impl Import {
    pub fn validate(&self) -> Result<(), crate::AppError> {
        crate::shared::validation::valid_id(&self.operation_id)?;
        if self.digest.len() != 64 || !self.digest.bytes().all(|byte| byte.is_ascii_hexdigit()) {
            return Err(crate::AppError::usage("invalid archive digest"));
        }
        Ok(())
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Receipt {
    pub operation_id: String,
    pub digest: String,
    pub instance: String,
    pub revision: i64,
    pub chats: u64,
    pub messages: u64,
}
