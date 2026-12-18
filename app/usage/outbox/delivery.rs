//! Network delivery runs separately from the durable SQLite writer.
use crate::{AppError, config};
use mash_protocol::{
    shared::client::usage,
    usage::{Fence, MAX_BATCH, Observation, Upload},
};
use rusqlite::{Connection, OptionalExtension, TransactionBehavior, params};
use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
    sync::{OnceLock, mpsc},
    time::{Duration, Instant},
};

const TICK: Duration = Duration::from_secs(20);
const MAX_LOGS: usize = 32;
const MAX_BODY_BYTES: usize = 44 * 1024;
static DELIVERY: OnceLock<Option<mpsc::SyncSender<PathBuf>>> = OnceLock::new();

pub(in crate::usage) fn schedule(configuration: &Path) {
    let delivery = DELIVERY.get_or_init(|| {
        let (sender, receiver) = mpsc::sync_channel(MAX_LOGS);
        std::thread::Builder::new()
            .name("mash-usage-delivery".into())
            .spawn(move || run(&receiver))
            .ok()?;
        Some(sender)
    });
    if let Some(delivery) = delivery {
        let _ = delivery.try_send(configuration.to_path_buf());
    }
}

fn run(receiver: &mpsc::Receiver<PathBuf>) {
    let Ok(runtime) = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
    else {
        return;
    };
    let mut known = BTreeMap::new();
    loop {
        match receiver.recv_timeout(TICK) {
            Ok(path) => {
                if known.len() < MAX_LOGS {
                    known.entry(path).or_insert_with(Instant::now);
                }
            }
            Err(mpsc::RecvTimeoutError::Timeout) => {}
            Err(mpsc::RecvTimeoutError::Disconnected) => return,
        }
        for (path, next) in &mut known {
            if Instant::now() >= *next {
                let _ = deliver(&runtime, path);
                *next = Instant::now() + TICK;
            }
        }
    }
}

fn io(error: rusqlite::Error) -> AppError {
    AppError::io(std::io::Error::other(error))
}

fn deliver(runtime: &tokio::runtime::Runtime, path: &Path) -> Result<(), AppError> {
    let configuration = config::load(Some(path))?;
    let Some(mut log) = super::super::store::existing(&super::super::path_for(path))? else {
        return Ok(());
    };
    let target = super::target(&configuration);
    {
        let target_id = target.as_deref();
        let transaction = log.transaction().map_err(io)?;
        transaction
            .execute(
                "DELETE FROM usage_outbox WHERE ?1 IS NULL OR target<>?1",
                [target_id],
            )
            .map_err(io)?;
        transaction
            .execute(
                "DELETE FROM usage_destinations WHERE ?1 IS NULL OR target<>?1",
                [target_id],
            )
            .map_err(io)?;
        transaction.commit().map_err(io)?;
    }
    let (Some(target), Some(server)) = (target, configuration.shared.as_ref()) else {
        return Ok(());
    };
    let has_pending: bool = log
        .query_row(
            "SELECT EXISTS(SELECT 1 FROM usage_outbox WHERE target=?1)",
            [&target],
            |row| row.get(0),
        )
        .map_err(io)?;
    if !has_pending {
        return Ok(());
    }
    let cached = cached_fence(&log, &target)?;
    let Some(fence) = runtime.block_on(usage::fence(server))? else {
        log.execute("DELETE FROM usage_outbox WHERE target=?1", [&target])
            .map_err(io)?;
        return Ok(());
    };
    let upload = prepare(&mut log, &target, cached.as_ref(), fence)?;
    if upload.observations.is_empty() {
        return Ok(());
    }
    let receipt = runtime.block_on(usage::upload(server, &upload))?;
    if receipt.acknowledged.iter().map(String::as_str).ne(upload
        .observations
        .iter()
        .map(|event| event.call_id.as_str()))
    {
        return Err(AppError::shared(
            "The usage receipt did not match its batch.",
        ));
    }
    let transaction = log.transaction().map_err(io)?;
    for event in receipt.acknowledged {
        transaction
            .execute(
                "DELETE FROM call_rows WHERE id=(
                    SELECT row_id FROM usage_outbox WHERE target=?1 AND call_id=?2
                 )",
                params![target, event],
            )
            .map_err(io)?;
    }
    transaction.commit().map_err(io)
}

fn cached_fence(connection: &Connection, target: &str) -> Result<Option<Fence>, AppError> {
    connection
        .query_row(
            "SELECT source_id,generation FROM usage_destinations WHERE target=?1",
            [target],
            |row| {
                Ok(Fence {
                    source_id: row.get(0)?,
                    generation: row.get(1)?,
                })
            },
        )
        .optional()
        .map_err(io)
}

fn prepare(
    connection: &mut Connection,
    target: &str,
    previous: Option<&Fence>,
    fence: Fence,
) -> Result<Upload, AppError> {
    let mut upload = Upload {
        fence,
        observations: Vec::new(),
    };
    let transaction = connection
        .transaction_with_behavior(TransactionBehavior::Immediate)
        .map_err(io)?;
    let current = cached_fence(&transaction, target)?;
    if current.as_ref() != previous && current.as_ref() != Some(&upload.fence) {
        return Ok(upload);
    }
    let fence = &upload.fence;
    transaction
        .execute(
            "INSERT INTO usage_destinations(target,source_id,generation) VALUES (?1,?2,?3)
             ON CONFLICT(target) DO UPDATE SET source_id=excluded.source_id,generation=excluded.generation",
            params![target, fence.source_id, fence.generation],
        )
        .map_err(io)?;
    // A row captured before first contact can bind only to a server which
    // has never erased usage for this group. A changed scope erases pending
    // observations that might contain forgotten history.
    transaction
        .execute(
            "DELETE FROM call_rows WHERE id IN (
                 SELECT row_id FROM usage_outbox WHERE target=?1
                 AND source_id IS NOT NULL AND (source_id<>?2 OR generation<>?3)
             )",
            params![target, fence.source_id, fence.generation],
        )
        .map_err(io)?;
    transaction
        .execute(
            "DELETE FROM usage_outbox WHERE target=?1 AND source_id IS NULL AND ?2<>0",
            params![target, fence.generation],
        )
        .map_err(io)?;
    transaction
        .execute(
            "UPDATE usage_outbox SET source_id=?2,generation=?3 WHERE target=?1 AND source_id IS NULL",
            params![target, fence.source_id, fence.generation],
        )
        .map_err(io)?;
    {
        let mut statement = transaction
            .prepare_cached(
                "SELECT body FROM usage_outbox WHERE target=?1 ORDER BY at_ms,row_id LIMIT ?2",
            )
            .map_err(io)?;
        let mut rows = statement
            .query(params![
                target,
                i64::try_from(MAX_BATCH).expect("usage batch fits in i64")
            ])
            .map_err(io)?;
        let mut bytes = 1024;
        while let Some(row) = rows.next().map_err(io)? {
            let body: String = row.get(0).map_err(io)?;
            bytes += body.len() + 1;
            if bytes > MAX_BODY_BYTES {
                break;
            }
            let event: Observation = serde_json::from_str(&body)
                .map_err(|_| AppError::internal("Invalid usage observation in the outbox."))?;
            upload.observations.push(event);
        }
    }
    transaction.commit().map_err(io)?;
    Ok(upload)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::usage::{Started, Surface, store};
    use serde_json::json;

    #[test]
    fn outbox_survives_reopen_and_discards_a_stale_capture() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("usage.sqlite3");
        let mut connection = store::open(&path).unwrap();
        let row = Started::now().call(Surface::Mcp, "search", json!({}));
        let id = row.call_id.clone().unwrap();
        store::insert_with_outbox(&mut connection, &[row], 0, Some("authorized")).unwrap();
        drop(connection);
        let mut connection = store::open(&path).unwrap();
        let original = Fence {
            source_id: "machine".into(),
            generation: 0,
        };
        let upload = prepare(&mut connection, "authorized", None, original.clone()).unwrap();
        assert_eq!(upload.observations[0].call_id, id);
        assert_eq!(
            prepare(
                &mut connection,
                "authorized",
                Some(&original),
                original.clone()
            )
            .unwrap()
            .observations,
            upload.observations,
        );
        let after_clear = Fence {
            generation: 1,
            ..original.clone()
        };
        let upload = prepare(
            &mut connection,
            "authorized",
            Some(&original),
            after_clear.clone(),
        )
        .unwrap();
        assert_eq!(upload.observations, [] as [Observation; 0]);
        let stale = prepare(
            &mut connection,
            "authorized",
            Some(&original),
            original.clone(),
        )
        .unwrap();
        assert_eq!(stale.observations, [] as [Observation; 0]);
        assert_eq!(
            cached_fence(&connection, "authorized").unwrap(),
            Some(after_clear)
        );
    }

    #[test]
    fn opting_out_returns_pending_rows_to_local_storage() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("config.toml");
        std::fs::write(
            &path,
            "version=1\nproviders={}\n[usage]\nupload_diagnostics=false\n[server]\napi_url=\"http://127.0.0.1:1\"\ngroup_id=\"group\"\nnode_id=\"machine\"\ntoken_env=\"MASH_TEST_API_TOKEN\"\n",
        )
        .unwrap();
        let mut connection = store::open(&crate::usage::path_for(&path)).unwrap();
        let row = Started::now().call(Surface::Mcp, "search", json!({}));
        store::insert_with_outbox(&mut connection, &[row], 0, Some("old-target")).unwrap();
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        deliver(&runtime, &path).unwrap();
        let state: String = connection
            .query_row("SELECT delivery FROM calls", [], |row| row.get(0))
            .unwrap();
        assert_eq!(state, "local_only");
    }

    #[test]
    fn default_delivery_replays_the_same_id_after_a_lost_acknowledgement() {
        use axum::{
            Json, Router, extract::State, http::StatusCode, response::IntoResponse, routing,
        };
        use mash_protocol::usage::Receipt;
        use std::sync::{Arc, Mutex};

        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        let listener = runtime
            .block_on(tokio::net::TcpListener::bind("127.0.0.1:0"))
            .unwrap();
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("config.toml");
        std::fs::write(
            &path,
            format!(
                "version=1\nproviders={{}}\n[server]\napi_url=\"http://{}\"\ngroup_id=\"group\"\nnode_id=\"machine\"\ntoken_env=\"MASH_TEST_API_TOKEN\"\n",
                listener.local_addr().unwrap()
            ),
        )
        .unwrap();
        let attempts = Arc::new(Mutex::new(Vec::new()));
        let app = Router::new()
            .route(
                "/v1/usage/fence",
                routing::get(|| async {
                    Json(Fence {
                        source_id: "machine".into(),
                        generation: 0,
                    })
                }),
            )
            .route(
                "/v1/usage/observations",
                routing::post(
                    |State(attempts): State<Arc<Mutex<Vec<Upload>>>>,
                     Json(upload): Json<Upload>| async move {
                        let mut attempts = attempts.lock().unwrap();
                        attempts.push(upload.clone());
                        if attempts.len() == 1 {
                            StatusCode::SERVICE_UNAVAILABLE.into_response()
                        } else {
                            Json(Receipt {
                                acknowledged: upload
                                    .observations
                                    .into_iter()
                                    .map(|event| event.call_id)
                                    .collect(),
                            })
                            .into_response()
                        }
                    },
                ),
            )
            .with_state(attempts.clone());
        let service = runtime.spawn(async move { axum::serve(listener, app).await.unwrap() });

        let target = super::super::target(&config::load(Some(&path)).unwrap()).unwrap();
        let log = crate::usage::path_for(&path);
        let mut connection = store::open(&log).unwrap();
        let mut row = Started::now().call(Surface::Mcp, "search", json!({"query":"private words"}));
        row.outcome = crate::usage::Outcome::Error;
        let id = row.call_id.clone().unwrap();
        store::insert_with_outbox(&mut connection, &[row], 0, Some(&target)).unwrap();
        drop(connection);
        assert!(deliver(&runtime, &path).is_err());
        deliver(&runtime, &path).unwrap();

        let attempts = attempts.lock().unwrap();
        assert_eq!(attempts.len(), 2);
        assert_eq!(attempts[0], attempts[1]);
        assert_eq!(attempts[1].observations[0].call_id, id);
        assert!(
            !serde_json::to_string(&attempts[0])
                .unwrap()
                .contains("private words")
        );
        let connection = store::open(&log).unwrap();
        let count: u32 = connection
            .query_row("SELECT count(*) FROM calls", [], |row| row.get(0))
            .unwrap();
        assert_eq!(count, 0);
        service.abort();
    }
}
