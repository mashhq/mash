//! What committing a long, growing chat costs the history database: bytes
//! uploaded, rows and WAL written and time taken per pass. Runs against a
//! disposable PostgreSQL named by `MASH_TEST_POSTGRES_URL` with generated
//! history only (GitHub #351). `MASH_MEASURE_MESSAGES` sets the chat's size.
use mash_model::AppError;
use mash_silver::ingestion::{Command, Upload};
use mash_sync::{history::HistoryStore, shared::server::Identity};
use serde_json::{Value, json};
use std::time::Instant;

#[tokio::main]
async fn main() {
    if let Err(error) = run().await {
        eprintln!("measurement failed: {error:?}");
        std::process::exit(1);
    }
}

struct Pass {
    sequence: u64,
    scans: u64,
}

/// One generated message: a turn of request, answer, tool call and result.
fn message(ordinal: usize, edit: u32) -> Value {
    let (role, content, tools) = match ordinal % 4 {
        0 => (
            "user",
            format!(
                "Please look at item {ordinal} and fix what fails. {}",
                "Context. ".repeat(20)
            ),
            json!({}),
        ),
        1 => (
            "assistant",
            format!(
                "I will check item {ordinal} first. {}",
                "Reasoning about the change. ".repeat(60)
            ),
            json!({}),
        ),
        2 => (
            "assistant",
            format!(
                "{{\"type\":\"commandExecution\",\"command\":\"cargo test item_{ordinal}\",\"status\":\"completed\",\"durationMs\":{ordinal}}}"
            ),
            json!({"tool_calls":[{"call_id":format!("call{ordinal}"),"name":"shell"}]}),
        ),
        _ => (
            "tool",
            format!(
                "{{\"type\":\"functionCallOutput\",\"output\":\"{}\"}}",
                "test result line ok\\n".repeat(150)
            ),
            json!({"tool_results":[{"call_id":format!("call{}", ordinal - 1)}]}),
        ),
    };
    json!({
        "id": format!("message-{ordinal}"),
        "ordinal": ordinal,
        "role": role,
        "context": {"kind": "linear"},
        "content": format!("{content} (version {edit})"),
        "dialogue_text": null,
        "created_at": 1_700_000_000_000_i64 + i64::try_from(ordinal).unwrap_or_default() * 1000,
        "attachments": [],
        "tools": tools,
        "origin": "person",
    })
}

fn begin(scan: &str, attempt: &str, base: Option<Value>) -> Value {
    let mut command = json!({
        "kind": "begin-source",
        "scan": scan,
        "attempt": attempt,
        "source": {"provider": "codex", "key": "a".repeat(64)},
        "stamp": {"size_bytes": 10, "modified_ns": 100, "fingerprint": "source", "interpretation_version": mash_silver::certificate::INTERPRETATION_VERSION},
        "chat": {
            "id": "long-chat", "source_session": null, "title": null, "project": null,
            "repository": null, "created_at": null, "updated_at": null, "subagent": null,
            "ssh_copy": false,
            "enrichment": {"version": 1, "title": null, "project": null, "repository": null,
                           "timestamps": {"created_at": null, "updated_at": null}},
        },
    });
    if let Some(base) = base {
        command["base"] = base;
    }
    command
}

async fn wal(store: &sqlx::PgPool) -> Result<i64, AppError> {
    sqlx::query_scalar("SELECT pg_wal_lsn_diff(pg_current_wal_lsn(),'0/0')::bigint")
        .fetch_one(store)
        .await
        .map_err(|_| AppError::internal("wal position"))
}

/// Rows inserted, updated and deleted in canonical and in staging tables.
async fn rows(pool: &sqlx::PgPool) -> Result<(i64, i64), AppError> {
    // Other sessions publish their counts when idle, at most once a second:
    // read until two readings two seconds apart agree.
    let mut last = (-1, -1);
    loop {
        tokio::time::sleep(std::time::Duration::from_secs(2)).await;
        let mut connection = pool
            .acquire()
            .await
            .map_err(|_| AppError::internal("connection"))?;
        sqlx::query("SELECT pg_stat_clear_snapshot()")
            .execute(&mut *connection)
            .await
            .map_err(|_| AppError::internal("stats"))?;
        let counts: (i64, i64) = sqlx::query_as("SELECT coalesce(sum(n_tup_ins+n_tup_upd+n_tup_del) FILTER (WHERE relname NOT LIKE 'ingestion%'),0)::bigint, coalesce(sum(n_tup_ins+n_tup_upd+n_tup_del) FILTER (WHERE relname LIKE 'ingestion%'),0)::bigint FROM pg_stat_user_tables WHERE schemaname='mash'")
            .fetch_one(&mut *connection)
            .await
            .map_err(|_| AppError::internal("stats"))?;
        if counts == last {
            return Ok(counts);
        }
        last = counts;
    }
}

impl Pass {
    async fn send(
        &mut self,
        store: &HistoryStore,
        identity: &Identity,
        command: Value,
        bytes: &mut usize,
    ) -> Result<String, AppError> {
        self.sequence += 1;
        let command: Command =
            serde_json::from_value(command).map_err(|_| AppError::internal("command"))?;
        let upload = Upload::new("installation".into(), self.sequence, command)?;
        *bytes += serde_json::to_vec(&upload).map_or(0, |encoded| encoded.len());
        let receipt = store.ingest(identity, &upload).await?;
        Ok(format!("{:?}", receipt.outcome))
    }

    /// Send messages `from..total` of the chat in one scan and report.
    #[expect(clippy::too_many_arguments, reason = "one measured pass")]
    #[expect(clippy::cast_precision_loss, reason = "megabytes, for reading")]
    async fn run(
        &mut self,
        label: &str,
        store: &HistoryStore,
        pool: &sqlx::PgPool,
        identity: &Identity,
        total: usize,
        from: usize,
        base: Option<Value>,
    ) -> Result<(), AppError> {
        if self.scans > 0 {
            // A long-lived database has statistics for its chats; a new one
            // gets them from autovacuum about a minute after the first pass.
            sqlx::query("ANALYZE")
                .execute(pool)
                .await
                .map_err(|_| AppError::internal("analyze"))?;
        }
        self.scans += 1;
        let scan = format!("scan-{}", self.scans);
        let attempt = format!("attempt-{}", self.scans);
        let (wal_before, (rows_before, staging_before)) = (wal(pool).await?, rows(pool).await?);
        let started = Instant::now();
        let mut bytes = 0;
        self.send(store, identity, json!({"kind":"start-scan","scan":scan,"provider":"codex","interpretation_version":mash_silver::certificate::INTERPRETATION_VERSION,"authoritative":false,"cutoff_modified_ns":null}), &mut bytes).await?;
        self.send(store, identity, begin(&scan, &attempt, base), &mut bytes)
            .await?;
        let messages: Vec<Value> = (from..total).map(|ordinal| message(ordinal, 0)).collect();
        for (index, chunk) in messages.chunks(128).enumerate() {
            self.send(store, identity, json!({"kind":"append-messages","attempt":attempt,"offset":index * 128,"messages":chunk}), &mut bytes).await?;
        }
        let committing = Instant::now();
        let outcome = self
            .send(
                store,
                identity,
                json!({"kind":"commit-source","attempt":attempt,"messages":total - from}),
                &mut bytes,
            )
            .await?;
        let commit_ms = committing.elapsed().as_millis();
        self.send(
            store,
            identity,
            json!({"kind":"finish-scan","scan":scan,"complete":false}),
            &mut bytes,
        )
        .await?;
        let total_ms = started.elapsed().as_millis();
        let (wal_after, (rows_after, staging_after)) = (wal(pool).await?, rows(pool).await?);
        println!(
            "{label}: outcome {outcome}, uploaded {:.1} MB, commit {commit_ms} ms, pass {total_ms} ms, WAL {:.1} MB, canonical rows written {}, staging rows {}",
            bytes as f64 / 1e6,
            (wal_after - wal_before) as f64 / 1e6,
            rows_after - rows_before,
            staging_after - staging_before,
        );
        Ok(())
    }
}

async fn run() -> Result<(), AppError> {
    let url = std::env::var("MASH_TEST_POSTGRES_URL")
        .map_err(|_| AppError::configuration("MASH_TEST_POSTGRES_URL"))?;
    let total: usize = std::env::var("MASH_MEASURE_MESSAGES")
        .ok()
        .and_then(|value| value.parse().ok())
        .unwrap_or(20_000);
    let store = HistoryStore::open(&url).await?;
    let pool = sqlx::PgPool::connect(&url)
        .await
        .map_err(|_| AppError::internal("connect"))?;
    let identity = Identity {
        group_id: format!("measure-{}", std::process::id()),
        node_id: "measure".into(),
        generation: String::new(),
        dimensions: 384,
    };
    store.admit(&identity).await?;
    let mut pass = Pass {
        sequence: 0,
        scans: 0,
    };
    pass.run(
        "first read, whole",
        &store,
        &pool,
        &identity,
        total,
        0,
        None,
    )
    .await?;
    pass.run(
        "3 appended, whole",
        &store,
        &pool,
        &identity,
        total + 3,
        0,
        None,
    )
    .await?;
    // DELTA BEGIN
    let mut chain = mash_silver::ingestion::chain::Chain::start();
    for ordinal in 0..total + 3 {
        let message: mash_silver::NormalizedMessage = serde_json::from_value(message(ordinal, 0))
            .map_err(|_| AppError::internal("message"))?;
        chain = chain.push(&message)?;
    }
    let base = json!({"messages": total + 3, "chain": chain.hex()});
    pass.run(
        "3 appended, delta",
        &store,
        &pool,
        &identity,
        total + 6,
        total + 3,
        Some(base),
    )
    .await?;
    // DELTA END
    store.retire(&identity).await?;
    Ok(())
}
