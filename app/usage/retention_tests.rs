use std::time::Duration;

use super::*;

fn call(tool: &str, arguments: serde_json::Value) -> Call {
    Started::now().call(Surface::Mcp, tool, arguments)
}

fn returning(tool: &str, response: serde_json::Value) -> Call {
    let mut row = call(tool, serde_json::json!({}));
    row.response = Some(Returned::Json(response));
    row
}

fn tools(path: &Path) -> Vec<String> {
    let connection = rusqlite::Connection::open(path).unwrap();
    let mut statement = connection
        .prepare("SELECT tool FROM calls ORDER BY id")
        .unwrap();
    statement
        .query_map([], |row| row.get(0))
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap()
}

fn count(path: &Path, table: &str) -> i64 {
    rusqlite::Connection::open(path)
        .unwrap()
        .query_row(&format!("SELECT COUNT(*) FROM {table}"), [], |row| {
            row.get(0)
        })
        .unwrap()
}

#[test]
fn pruning_deletes_old_calls_and_their_results_a_batch_at_a_time() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join(FILE_NAME);
    let mut connection = store::open(&path).unwrap();
    let old = retention::PRUNE_BATCH + 3;
    let rows: Vec<Call> = (0..old)
        .map(|at| {
            let mut row = returning("search", serde_json::json!({"results": [{"chat_id": "c"}]}));
            row.at_ms = at;
            row
        })
        .chain(std::iter::once(returning("view", serde_json::json!({}))))
        .collect();
    store::insert(&mut connection, &rows, 0).unwrap();
    let cutoff = old;
    let first = retention::prune(&mut connection, cutoff).unwrap();
    assert_eq!(i64::try_from(first).unwrap(), retention::PRUNE_BATCH);
    assert_eq!(retention::prune(&mut connection, cutoff).unwrap(), 3);
    assert_eq!(retention::prune(&mut connection, cutoff).unwrap(), 0);
    assert_eq!(tools(&path), ["view"]);
    assert_eq!(
        count(&path, "result_rows"),
        0,
        "results go with their calls"
    );
}

#[test]
fn the_writer_keeps_only_what_the_configured_retention_allows() {
    let directory = tempfile::tempdir().unwrap();
    let configuration = directory.path().join("config.toml");
    std::fs::write(
        &configuration,
        "version = 1\nproviders = {}\n[usage]\nretention_days = 1\n",
    )
    .unwrap();
    let path = path_for(&configuration);
    let mut connection = store::open(&path).unwrap();
    let mut stale = call("search", serde_json::json!({}));
    stale.at_ms -= 2 * 86_400_000;
    let mut recent = call("view", serde_json::json!({}));
    recent.at_ms -= 3_600_000;
    store::insert(&mut connection, &[stale, recent], 0).unwrap();
    drop(connection);
    record(&configuration, call("status", serde_json::json!({})));
    assert!(flush(Duration::from_secs(5)));
    assert_eq!(tools(&path), ["view", "status"]);
}

#[test]
fn forgetting_a_chat_deletes_every_call_that_named_it() {
    let directory = tempfile::tempdir().unwrap();
    let configuration = directory.path().join("config.toml");
    let path = path_for(&configuration);
    let mut connection = store::open(&path).unwrap();
    let mut from_the_chat = call("search", serde_json::json!({"query": "q"}));
    from_the_chat.caller_session = Some("gone".to_owned());
    let rows = [
        returning(
            "search",
            serde_json::json!({"results": [{"chat_id": "gone"}, {"chat_id": "kept"}]}),
        ),
        returning(
            "search",
            serde_json::json!({"results": [{"message_id": "m", "chat_id": "gone"}]}),
        ),
        call("view", serde_json::json!({"id": "gone", "context": "2"})),
        from_the_chat,
        // Naming it inside other text, or another chat, is not naming it.
        call("search", serde_json::json!({"query": "gone fishing"})),
        returning(
            "search",
            serde_json::json!({"results": [{"chat_id": "kept"}]}),
        ),
        returning(
            "list-records",
            serde_json::json!({"records": [{"id": "record/a/1"}]}),
        ),
    ];
    store::insert(&mut connection, &rows, 0).unwrap();
    assert_eq!(forget(&configuration, Forgotten::Chat("gone")).unwrap(), 4);
    assert_eq!(tools(&path), ["search", "search", "list-records"]);
    assert_eq!(
        count(&path, "result_rows"),
        2,
        "the kept calls keep their results"
    );
    assert_eq!(
        forget(&configuration, Forgotten::Record("record/a/1")).unwrap(),
        1
    );
    assert_eq!(tools(&path), ["search", "search"]);
}

#[test]
fn forgetting_without_a_log_creates_none() {
    let directory = tempfile::tempdir().unwrap();
    let configuration = directory.path().join("config.toml");
    assert_eq!(forget(&configuration, Forgotten::Chat("c")).unwrap(), 0);
    assert!(!path_for(&configuration).exists());
}

#[test]
fn the_forget_call_does_not_name_what_it_forgot() {
    let mut row = call("forget", serde_json::json!({"id": "gone", "yes": "true"}));
    row.details = Some(Details {
        forgotten: Some("gone".to_owned()),
        ..Details::default()
    });
    scrub(&mut row);
    assert_eq!(
        row.arguments,
        serde_json::json!({"id": "[FORGOTTEN]", "yes": "true"})
    );
}

#[test]
fn a_version_two_log_gains_the_chat_of_each_result() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join(FILE_NAME);
    let connection = rusqlite::Connection::open(&path).unwrap();
    connection
        .execute_batch(&format!(
            "{} {} CREATE VIEW calls AS SELECT id FROM call_rows;
             CREATE VIEW call_results AS SELECT call_id FROM result_rows;
             PRAGMA user_version = 2;
             INSERT INTO call_rows (at_ms, surface, tool, arguments, outcome, duration_ms,
               process_id, build) VALUES (1, 'cli', 'search', '{{}}', 'ok', 3, 7, 'old');
             INSERT INTO result_rows (call_id, position, kind, item_id) VALUES (1, 0, 'message', 'm');",
            store::SCHEMA,
            store::VERSION_2,
        ))
        .unwrap();
    drop(connection);
    let connection = store::open(&path).unwrap();
    let version: i64 = connection
        .pragma_query_value(None, "user_version", |row| row.get(0))
        .unwrap();
    assert_eq!(version, 3);
    let kept: (String, Option<String>) = connection
        .query_row("SELECT id, chat_id FROM call_results", [], |row| {
            Ok((row.get(0)?, row.get(1)?))
        })
        .unwrap();
    assert_eq!(kept, ("m".to_owned(), None));
}
