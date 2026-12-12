//! Call identity follows the trace across tasks and survives the local writer.
use super::*;

fn earlier(path: &Path) -> rusqlite::Connection {
    let connection = rusqlite::Connection::open(path).unwrap();
    connection
        .execute_batch(&format!(
            "{} {} {} PRAGMA user_version=3;
         INSERT INTO call_rows(at_ms,surface,tool,arguments,outcome,duration_ms,process_id,build)
         VALUES(1000,'cli','search','{{}}','ok',5,1,'test');
         CREATE VIEW calls AS SELECT id FROM call_rows;",
            store::SCHEMA,
            store::VERSION_2,
            store::VERSION_3,
        ))
        .unwrap();
    connection
}

#[test]
fn previous_local_log_keeps_old_rows_and_exposes_new_call_ids() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join(FILE_NAME);
    drop(earlier(&path));
    let mut connection = store::open(&path).unwrap();
    let trace = Trace::default();
    let mut call = Started::now().call(Surface::Cli, "search", serde_json::json!({}));
    call.traced(&trace);
    let id = call.call_id.clone().unwrap();
    assert_eq!(id.len(), 32);
    store::insert(&mut connection, &[call], 0).unwrap();
    let ids = connection
        .prepare("SELECT call_id FROM calls ORDER BY id")
        .unwrap()
        .query_map([], |row| row.get::<_, Option<String>>(0))
        .unwrap()
        .collect::<Result<Vec<_>, _>>()
        .unwrap();
    assert_eq!(ids, vec![None, Some(id)]);
}

#[test]
fn interrupted_local_call_upgrade_rolls_back_and_retries() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join(FILE_NAME);
    let connection = earlier(&path);
    // Fail after ADD COLUMN, proving it and the version stamp are atomic.
    connection
        .execute_batch("CREATE INDEX call_rows_call ON call_rows(tool)")
        .unwrap();
    assert!(store::open(&path).is_err());
    let version: i64 = connection
        .pragma_query_value(None, "user_version", |r| r.get(0))
        .unwrap();
    assert_eq!(version, 3);
    assert!(connection.prepare("SELECT call_id FROM call_rows").is_err());
    connection
        .execute_batch("DROP INDEX call_rows_call")
        .unwrap();
    drop(connection);
    let connection = store::open(&path).unwrap();
    let row: (i64, Option<String>) = connection
        .query_row("SELECT at_ms,call_id FROM calls", [], |r| {
            Ok((r.get(0)?, r.get(1)?))
        })
        .unwrap();
    assert_eq!(row, (1000, None));
}

#[tokio::test]
async fn concurrent_calls_keep_distinct_ids_and_carried_tasks_keep_their_call() {
    let first = Trace::default();
    let second = Trace::default();
    assert_ne!(first.call_id, second.call_id);
    let barrier = std::sync::Arc::new(tokio::sync::Barrier::new(2));
    let run = |trace: Trace| {
        let barrier = barrier.clone();
        tokio::spawn(async move {
            trace
                .scope(async {
                    tokio::spawn(Trace::carried(async move {
                        barrier.wait().await;
                        let active = Trace::current().unwrap();
                        let mut row =
                            Started::now().call(Surface::Mcp, "search", serde_json::json!({}));
                        row.traced(&active);
                        row.call_id
                    }))
                    .await
                    .unwrap()
                })
                .await
        })
    };
    let (a, b) = tokio::join!(run(first.clone()), run(second.clone()));
    assert_eq!(a.unwrap(), first.call_id);
    assert_eq!(b.unwrap(), second.call_id);
    assert!(Trace::current().is_none());
}
