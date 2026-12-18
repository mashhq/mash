//! Durable client observations. They are admitted with their local usage row.
use super::{Call, references::Reference};
use crate::config::ResolvedConfig;
use mash_protocol::usage::{Client, Command, MAX_RANKS, MAX_SUBJECTS, Observation, Rank, Subject};
use rusqlite::{Transaction, params};

mod delivery;
pub(super) use delivery::schedule;

pub(super) const SCHEMA: &str = "
CREATE TABLE usage_destinations (
    target TEXT PRIMARY KEY,
    source_id TEXT NOT NULL,
    generation INTEGER NOT NULL
);
CREATE TABLE usage_outbox (
    row_id INTEGER PRIMARY KEY,
    call_id TEXT NOT NULL UNIQUE,
    target TEXT NOT NULL,
    source_id TEXT,
    generation INTEGER,
    at_ms INTEGER NOT NULL,
    body TEXT NOT NULL,
    CHECK ((source_id IS NULL) = (generation IS NULL))
);
CREATE INDEX usage_outbox_delivery ON usage_outbox(target,at_ms,row_id);
CREATE TRIGGER delete_usage_observation AFTER DELETE ON call_rows
BEGIN
    DELETE FROM result_rows WHERE call_id = OLD.id;
    DELETE FROM usage_outbox WHERE row_id = OLD.id;
END;
";

const MAX_PENDING: i64 = 512;
const MAX_EVENT_BYTES: usize = 8192;

/// A pending observation names this destination, so changing a node's
/// configuration cannot send old events to a different service.
pub(super) fn target(configuration: &ResolvedConfig) -> Option<String> {
    let server = configuration
        .shared
        .as_ref()
        .filter(|_| configuration.usage.upload_diagnostics)?;
    let address = server.api_url.trim_end_matches('/');
    let key = serde_json::to_vec(&(address, &server.group_id, &server.node_id)).ok()?;
    Some(blake3::hash(&key).to_hex().to_string())
}

pub(super) fn persist(
    transaction: &Transaction<'_>,
    row_id: i64,
    row: &Call,
    references: &[Reference],
    target: &str,
) -> rusqlite::Result<()> {
    let Some(event) = observation(row, references) else {
        return Ok(());
    };
    let Ok(body) = serde_json::to_string(&event) else {
        return Ok(());
    };
    if body.len() > MAX_EVENT_BYTES {
        return Ok(());
    }
    transaction.execute(
        "INSERT INTO usage_outbox(row_id,call_id,target,source_id,generation,at_ms,body)
         SELECT ?1,?2,?3,d.source_id,d.generation,?4,?5
         FROM (SELECT ?3 AS target) t LEFT JOIN usage_destinations d USING (target)
         WHERE (SELECT count(*) FROM usage_outbox) < ?6
         ON CONFLICT(call_id) DO NOTHING",
        params![
            row_id,
            event.call_id,
            target,
            event.at_ms,
            body,
            MAX_PENDING
        ],
    )?;
    Ok(())
}

fn observation(row: &Call, references: &[Reference]) -> Option<Observation> {
    let command = command(&row.tool)
        .or_else(|| row.details.as_ref()?.operation.and_then(command))
        .unwrap_or(Command::Other);
    let subjects: Vec<_> = references
        .iter()
        .filter_map(subject)
        .take(MAX_SUBJECTS)
        .collect();
    let ranks = row
        .details
        .iter()
        .flat_map(|details| &details.ranked)
        .take(MAX_RANKS)
        .map(|rank| Rank {
            subject_index: rank.node.as_ref().and_then(|node| {
                subjects.iter().position(|subject| {
                    matches!(subject, Subject::Chat { node: holder, chat } if holder == node && chat == &rank.id)
                })
            }).and_then(|index| u32::try_from(index).ok()),
            score: rank.score,
            fusion_score: rank.fusion_score,
            rerank_score: rank.rerank_score,
            lexical_score: rank.lexical_score,
            semantic_score: rank.semantic_score,
        })
        .collect();
    Some(Observation {
        call_id: row.call_id.clone()?,
        at_ms: row.at_ms,
        command,
        surface: row.surface,
        client: row.client.as_deref().map(client),
        outcome: row.outcome,
        error_kind: row
            .error_kind
            .as_deref()
            .and_then(mash_model::ErrorKind::parse),
        duration_ms: row.duration_ms,
        result_count: row.result_count,
        ranks,
        subjects,
    })
}

fn command(name: &str) -> Option<Command> {
    match name {
        "search" | "live_search" | "/api/search" | "/api/search/live" | "/api/search/stream" => {
            Some(Command::Search)
        }
        "view" | "chat_page" | "/api/view" | "/api/chat" => Some(Command::View),
        "list-chats" | "list_chats" => Some(Command::ListChats),
        "list_records" | "records list" | "/api/records" => Some(Command::ListRecords),
        "get_record" | "records get" | "/api/record" => Some(Command::GetRecord),
        "recall_records" | "records recall" => Some(Command::RecallRecords),
        "query" | "query_analytics" | "query_analytics_builder" => Some(Command::Query),
        "analyze_history" => Some(Command::Analyze),
        "index" => Some(Command::Index),
        "status" => Some(Command::Status),
        "forget" => Some(Command::Forget),
        _ => None,
    }
}

fn client(name: &str) -> Client {
    match name.to_ascii_lowercase().as_str() {
        "codex" | "codex-cli" => Client::Codex,
        "claude-code" => Client::ClaudeCode,
        "github-copilot" | "copilot" => Client::Copilot,
        "opencode" => Client::OpenCode,
        "cursor" => Client::Cursor,
        "antigravity" => Client::Antigravity,
        "raycast" => Client::Raycast,
        "chrome" => Client::Chrome,
        "edge" => Client::Edge,
        "firefox" => Client::Firefox,
        "safari" => Client::Safari,
        "webkit" => Client::WebKit,
        _ => Client::Other,
    }
}

fn subject(reference: &Reference) -> Option<Subject> {
    let node = reference.node.clone()?;
    match reference.kind {
        "chat" => Some(Subject::Chat {
            node,
            chat: reference.id.clone(),
        }),
        "record" => Some(Subject::Record {
            node,
            record: reference.id.clone(),
        }),
        _ => Some(Subject::Chat {
            node,
            chat: reference.chat.clone()?,
        }),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::usage::{Started, Surface, store};
    use serde_json::json;

    #[test]
    fn outbox_only_admits_new_eligible_rows_and_erases_with_the_local_call() {
        let directory = tempfile::tempdir().unwrap();
        let mut connection = store::open(&directory.path().join("usage.sqlite3")).unwrap();
        let row = || {
            let mut call = Started::now().call(Surface::Mcp, "search", json!({"query":"private"}));
            call.error_message = Some("private error text".into());
            call
        };
        store::insert(&mut connection, &[row()], 0).unwrap();
        let report = row();
        let id = report.call_id.clone().unwrap();
        store::insert_with_outbox(&mut connection, &[report], 0, Some("authorized")).unwrap();
        let body: String = connection
            .query_row("SELECT body FROM usage_outbox", [], |row| row.get(0))
            .unwrap();
        assert!(!body.contains("private"));
        let observation: Observation = serde_json::from_str(&body).unwrap();
        assert_eq!(observation.call_id, id);
        connection
            .execute("DELETE FROM call_rows WHERE call_id=?1", [&id])
            .unwrap();
        let pending: u32 = connection
            .query_row("SELECT count(*) FROM usage_outbox", [], |row| row.get(0))
            .unwrap();
        assert_eq!(pending, 0);
    }
}
