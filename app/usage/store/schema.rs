//! The local usage database's schema and versioned upgrades.
use super::io;
use crate::AppError;
use rusqlite::Connection;

const SCHEMA_VERSION: i64 = 5;

/// The tables are internal and may change between versions. The `calls` and
/// `call_results` views are the documented surface people query (see
/// `docs/usage-log.md`): their columns keep their names and meaning across
/// upgrades, and a migration that changes the tables recreates the views to
/// match.
pub(in crate::usage) const SCHEMA: &str = "
CREATE TABLE call_rows (
    id INTEGER PRIMARY KEY,
    at_ms INTEGER NOT NULL,
    surface TEXT NOT NULL,
    client TEXT,
    client_version TEXT,
    tool TEXT NOT NULL,
    arguments TEXT NOT NULL,
    outcome TEXT NOT NULL,
    error_kind TEXT,
    error_message TEXT,
    duration_ms INTEGER NOT NULL,
    result_count INTEGER,
    response_bytes INTEGER,
    results_total INTEGER,
    session TEXT,
    process_id INTEGER NOT NULL,
    build TEXT NOT NULL,
    cwd TEXT
);
CREATE INDEX call_rows_at ON call_rows (at_ms);
CREATE INDEX call_rows_tool ON call_rows (tool, at_ms);
CREATE TABLE result_rows (
    call_id INTEGER NOT NULL REFERENCES call_rows (id) ON DELETE CASCADE,
    position INTEGER NOT NULL,
    kind TEXT NOT NULL,
    record_kind TEXT,
    item_id TEXT NOT NULL,
    node TEXT,
    PRIMARY KEY (call_id, position)
);
CREATE INDEX result_rows_item ON result_rows (kind, record_kind);
CREATE TABLE settings (key TEXT PRIMARY KEY, value TEXT NOT NULL);
CREATE TABLE counters (key TEXT PRIMARY KEY, value INTEGER NOT NULL);
";

/// Version 2 adds what the core notes about a call (`details`), the machine
/// and the calling agent's session, and each result's scores.
pub(in crate::usage) const VERSION_2: &str = "
ALTER TABLE call_rows ADD COLUMN node TEXT;
ALTER TABLE call_rows ADD COLUMN platform TEXT;
ALTER TABLE call_rows ADD COLUMN caller_session TEXT;
ALTER TABLE call_rows ADD COLUMN details TEXT;
ALTER TABLE result_rows ADD COLUMN score REAL;
ALTER TABLE result_rows ADD COLUMN fusion_score REAL;
ALTER TABLE result_rows ADD COLUMN rerank_score REAL;
ALTER TABLE result_rows ADD COLUMN lexical_score REAL;
ALTER TABLE result_rows ADD COLUMN semantic_score REAL;
ALTER TABLE result_rows ADD COLUMN lexical_match INTEGER;
ALTER TABLE result_rows ADD COLUMN matches INTEGER;
CREATE INDEX call_rows_caller ON call_rows (caller_session, at_ms);
";

/// Version 3 keeps the chat a returned message or attachment belongs to, so
/// forgetting a chat finds every call that returned part of it, and indexes
/// what forgetting looks up.
pub(in crate::usage) const VERSION_3: &str = "
ALTER TABLE result_rows ADD COLUMN chat_id TEXT;
CREATE INDEX result_rows_named ON result_rows (item_id);
CREATE INDEX result_rows_chat ON result_rows (chat_id) WHERE chat_id IS NOT NULL;
";

/// Version 4 links a call to the service requests made while serving it.
const VERSION_4: &str = "
ALTER TABLE call_rows ADD COLUMN call_id TEXT;
CREATE INDEX call_rows_call ON call_rows (call_id) WHERE call_id IS NOT NULL;
";

/// The views over the current tables; a migration drops and recreates them.
const VIEWS: &str = "
DROP VIEW IF EXISTS calls;
DROP VIEW IF EXISTS call_results;
CREATE VIEW calls AS SELECT
    id,
    strftime('%Y-%m-%dT%H:%M:%fZ', at_ms / 1000.0, 'unixepoch') AS at,
    at_ms,
    surface,
    client,
    client_version,
    tool,
    arguments,
    outcome,
    error_kind,
    error_message,
    duration_ms,
    result_count,
    response_bytes,
    results_total,
    results_total > (SELECT COUNT(*) FROM result_rows WHERE call_id = call_rows.id) AS results_truncated,
    session,
    process_id AS pid,
    build,
    cwd AS project,
    node,
    platform,
    caller_session,
    details,
    call_id,
    CASE WHEN EXISTS (SELECT 1 FROM usage_outbox WHERE row_id = call_rows.id)
         THEN 'pending' ELSE 'local_only' END AS delivery
FROM call_rows;
CREATE VIEW call_results AS SELECT
    call_id,
    position,
    kind,
    record_kind,
    item_id AS id,
    node,
    score,
    fusion_score,
    rerank_score,
    lexical_score,
    semantic_score,
    lexical_match,
    matches,
    chat_id
FROM result_rows;
";

fn version(connection: &Connection) -> Result<i64, AppError> {
    connection
        .pragma_query_value(None, "user_version", |row| row.get(0))
        .map_err(|error| io(&error))
}

pub(super) fn migrate(connection: &Connection) -> Result<(), AppError> {
    match version(connection)? {
        SCHEMA_VERSION => return Ok(()),
        newer if newer > SCHEMA_VERSION => {
            return Err(AppError::configuration(format!(
                "the usage log is version {newer}, newer than this Mash ({SCHEMA_VERSION}); upgrade Mash to read it"
            )));
        }
        _ => {}
    }
    // Another process may upgrade the log at the same moment, so the steps
    // are chosen from the version read once the write lock is held.
    connection
        .execute_batch("BEGIN IMMEDIATE")
        .map_err(|error| io(&error))?;
    let upgraded = version(connection).and_then(|version| {
        let outbox = super::super::outbox::SCHEMA;
        let steps = match version {
            0 => format!("{SCHEMA} {VERSION_2} {VERSION_3} {VERSION_4} {outbox} {VIEWS}"),
            1 => format!("{VERSION_2} {VERSION_3} {VERSION_4} {outbox} {VIEWS}"),
            2 => format!("{VERSION_3} {VERSION_4} {outbox} {VIEWS}"),
            3 => format!("{VERSION_4} {outbox} {VIEWS}"),
            4 => format!("{outbox} {VIEWS}"),
            _ => String::new(),
        };
        let stamp = if steps.is_empty() {
            String::new()
        } else {
            format!("PRAGMA user_version = {SCHEMA_VERSION};")
        };
        connection
            .execute_batch(&format!("{steps} {stamp} COMMIT;"))
            .map_err(|error| io(&error))
    });
    if upgraded.is_err() {
        let _ = connection.execute_batch("ROLLBACK");
    }
    upgraded
}
