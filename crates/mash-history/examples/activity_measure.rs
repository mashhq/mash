//! Session and busy-time queries timed through the real scoped views and the
//! restricted analytics login, against a disposable copy loaded with
//! metadata only. `migrate URL` brings an empty database to this build's
//! schema; `measure URL READER_URL` prints medians as JSON. Counts and times
//! only: no identifiers, titles or text leave memory.
use mash_history::history::{HistoryStore, analytics};
use mash_protocol::shared::server::Identity;
use std::time::Instant;

const END_MS: i64 = 1_796_601_600_000; // 2026-12-07T00:00Z, as the research
const DAY: i64 = 86_400_000;
const RUNS: usize = 5;

#[tokio::main]
async fn main() {
    let arguments: Vec<String> = std::env::args().skip(1).collect();
    let result = match arguments.first().map(String::as_str) {
        Some("migrate") => HistoryStore::open(&arguments[1]).await.map(|_| ()),
        Some("measure") => measure(&arguments[1], &arguments[2]).await,
        Some("statements") => {
            statements(&arguments[1], &arguments[2], &arguments[3], &arguments[4]).await
        }
        Some("explain") => {
            explain(&arguments[1], &arguments[2], &arguments[3], &arguments[4]).await
        }
        _ => {
            eprintln!("usage: activity_measure migrate URL | measure URL READER_URL");
            std::process::exit(2);
        }
    };
    if let Err(error) = result {
        // Only the kind and the service's own message: the copy holds no text.
        eprintln!(
            "measurement failed: {:?} {}",
            error.error.kind, error.error.message
        );
        std::process::exit(1);
    }
}

fn request(value: serde_json::Value) -> analytics::builder::Request {
    serde_json::from_value(value).expect("a builder request")
}

#[expect(
    clippy::too_many_lines,
    reason = "one table of requests and windows, timed the same way"
)]
async fn measure(url: &str, reader: &str) -> Result<(), mash_model::AppError> {
    let store = HistoryStore::open_with_analytics(url, reader).await?;
    let nodes: Vec<String> = ["ares", "dev-macbook", "personal-macbook", "xenia"]
        .into_iter()
        .map(str::to_owned)
        .collect();
    let identity = Identity {
        group_id: "bench".into(),
        node_id: nodes[0].clone(),
        generation: String::new(),
        dimensions: 0,
    };
    let mut report = serde_json::Map::new();
    for (window, days) in [
        ("1d", Some(1)),
        ("7d", Some(7)),
        ("30d", Some(30)),
        ("90d", Some(90)),
        ("all", None),
    ] {
        let selection =
            days.map(|days| serde_json::json!({"start": END_MS - days * DAY, "end": END_MS}));
        let mut row = serde_json::Map::new();
        for (name, idle, body) in [
            (
                "sessions chart",
                30.0,
                serde_json::json!({"measures":[{"name":"sessions"}],
                "group_by":[{"kind":"time","field":"started_at","bucket":"day","timezone":"UTC","alias":"day"},"agent"]}),
            ),
            (
                "session rows",
                30.0,
                serde_json::json!({"grain":"sessions","select":["source_id","chat_id","session_number","elapsed_minutes","message_count"]}),
            ),
            (
                "query-time sessions chart",
                30.000_000_1,
                serde_json::json!({"measures":[{"name":"sessions"}],
                "group_by":[{"kind":"time","field":"started_at","bucket":"day","timezone":"UTC","alias":"day"},"agent"]}),
            ),
            (
                "query-time session rows",
                30.000_000_1,
                serde_json::json!({"grain":"sessions","select":["source_id","chat_id","session_number","elapsed_minutes","message_count"]}),
            ),
            (
                "prompts by day (unchanged baseline)",
                30.0,
                serde_json::json!({"measures":[{"name":"prompts"}],
                "group_by":[{"kind":"time","field":"created_at","bucket":"day","timezone":"UTC","alias":"day"},"agent"]}),
            ),
            (
                "busy time",
                30.0,
                serde_json::json!({"measures":[{"name":"active_minutes"},{"name":"busy_minutes"}],"group_by":["agent"]}),
            ),
        ] {
            let mut body = body;
            body["version"] = 1.into();
            if f64::to_bits(idle) != 30.0_f64.to_bits() {
                body["session"] = serde_json::json!({"idle_minutes": idle});
            }
            body["limits"] = serde_json::json!({"max_rows": 100_000, "max_bytes": 16_000_000, "timeout_ms": 120_000});
            if let Some(selection) = &selection {
                body["selection"] = selection.clone();
            }
            let mut times = Vec::new();
            let mut database = Vec::new();
            let mut rows = 0;
            for run in 0..=RUNS {
                let started = Instant::now();
                let result = store
                    .analyze_builder(&identity, &nodes, request(body.clone()))
                    .await?;
                if run > 0 {
                    times.push(started.elapsed().as_secs_f64() * 1000.0);
                    database.push(result.timing_ms.database);
                }
                rows = result.result.rows.len();
            }
            times.sort_by(f64::total_cmp);
            database.sort_by(f64::total_cmp);
            row.insert(
                name.into(),
                serde_json::json!({
                    "median_ms": (times[RUNS / 2] * 10.0).round() / 10.0,
                    "database_ms": (database[RUNS / 2] * 10.0).round() / 10.0,
                    "rows": rows
                }),
            );
        }
        // Wall-clock busy time across chats: the stored spans merged again,
        // against every tool call merged at query time.
        for (name, sql) in [
            ("wall-clock busy from spans", SPANS),
            ("wall-clock busy from tool calls", CALLS),
        ] {
            let mut times = Vec::new();
            for run in 0..=RUNS {
                let started = Instant::now();
                let query = analytics::Query {
                    nodes: None,
                    selection: days.map(|days| analytics::QueryScope {
                        start: Some(END_MS - days * DAY),
                        end: Some(END_MS),
                        ..Default::default()
                    }),
                    sql: sql.into(),
                    parameters: std::collections::BTreeMap::default(),
                    limits: analytics::Limits {
                        timeout_ms: 120_000,
                        ..Default::default()
                    },
                };
                store.analyze(&identity, &nodes, &query).await?;
                if run > 0 {
                    times.push(started.elapsed().as_secs_f64() * 1000.0);
                }
            }
            times.sort_by(f64::total_cmp);
            row.insert(
                name.into(),
                serde_json::json!({"median_ms": (times[RUNS / 2] * 10.0).round() / 10.0}),
            );
        }
        report.insert(window.into(), serde_json::Value::Object(row));
        eprintln!("{window} done");
    }
    println!(
        "{}",
        serde_json::to_string_pretty(&report).unwrap_or_default()
    );
    Ok(())
}

const SPANS: &str = "WITH m AS (SELECT started_at AS a, ended_at AS e, max(ended_at) OVER (ORDER BY started_at, ended_at ROWS BETWEEN UNBOUNDED PRECEDING AND 1 PRECEDING) AS pm FROM activity_spans WHERE kind = 'tool'), g AS (SELECT a, e, sum(CASE WHEN pm IS NULL OR a > pm THEN 1 ELSE 0 END) OVER (ORDER BY a, e ROWS UNBOUNDED PRECEDING) AS grp FROM m) SELECT sum(extract(epoch FROM e2 - a2)) / 3600 AS hours FROM (SELECT min(a) AS a2, max(e) AS e2 FROM g GROUP BY grp) islands";

const CALLS: &str = "WITH m AS (SELECT started_at AS a, started_at + duration_ms * interval '1 millisecond' AS e FROM tool_calls WHERE started_at IS NOT NULL AND duration_ms > 0), n AS (SELECT a, e, max(e) OVER (ORDER BY a, e ROWS BETWEEN UNBOUNDED PRECEDING AND 1 PRECEDING) AS pm FROM m), g AS (SELECT a, e, sum(CASE WHEN pm IS NULL OR a > pm THEN 1 ELSE 0 END) OVER (ORDER BY a, e ROWS UNBOUNDED PRECEDING) AS grp FROM n) SELECT sum(extract(epoch FROM e2 - a2)) / 3600 AS hours FROM (SELECT min(a) AS a2, max(e) AS e2 FROM g GROUP BY grp) islands";

/// `explain URL READER_URL DAYS REQUEST_JSON`: the plan of one builder
/// request as the restricted reader runs it, timings only.
async fn explain(
    url: &str,
    reader: &str,
    days: &str,
    body: &str,
) -> Result<(), mash_model::AppError> {
    use sqlx::Arguments;
    let store = HistoryStore::open_with_analytics(url, reader).await?;
    let nodes: Vec<String> = ["ares", "dev-macbook", "personal-macbook", "xenia"]
        .into_iter()
        .map(str::to_owned)
        .collect();
    let days: i64 = days.parse().unwrap_or(0);
    let mut body: serde_json::Value = serde_json::from_str(body).expect("JSON");
    body["version"] = 1.into();
    let selection =
        (days > 0).then(|| serde_json::json!({"start": END_MS - days * DAY, "end": END_MS}));
    if let Some(selection) = &selection {
        body["selection"] = selection.clone();
    }
    let inspection = analytics::builder::compile(&request(body)).expect("compiles");
    let names: Vec<String> = inspection.query.parameters.keys().cloned().collect();
    let checked = analytics::sql::check(&inspection.query.sql, &names).expect("checks");
    let context = serde_json::json!({"nodes": nodes, "selection": selection});
    let mut arguments = sqlx::postgres::PgArguments::default();
    arguments.add("bench").expect("bind");
    arguments.add(sqlx::types::Json(&context)).expect("bind");
    for name in &checked.parameters {
        match &inspection.query.parameters[name] {
            analytics::Scalar::Integer(value) => arguments.add(*value).expect("bind"),
            analytics::Scalar::Number(value) => arguments.add(*value).expect("bind"),
            analytics::Scalar::Text(value) => arguments.add(value.clone()).expect("bind"),
            analytics::Scalar::Boolean(value) => arguments.add(*value).expect("bind"),
            analytics::Scalar::Null => panic!("null parameter"),
        }
    }
    let tools = if checked.uses_tool_calls {
        include_str!("../src/history/analytics/tools.sql")
    } else {
        ""
    };
    let sql = format!(
        "EXPLAIN (ANALYZE, BUFFERS, COSTS OFF) {}{tools} SELECT * FROM ({}) q",
        include_str!("../src/history/analytics/scope.sql"),
        checked.sql
    );
    let mut session = store.analytics_session("bench", &nodes, 120_000).await?;
    if std::env::var_os("NO_NESTLOOP").is_some() {
        sqlx::query("SELECT set_config('enable_nestloop','off',true)")
            .execute(session.connection())
            .await
            .expect("setting");
    }
    let rows: Vec<String> = sqlx::query_scalar_with(sqlx::AssertSqlSafe(sql), arguments)
        .fetch_all(session.connection())
        .await
        .expect("explain");
    for row in rows {
        println!("{row}");
    }
    session.finish().await
}

/// `statements URL READER_URL DAYS FILE`: each `NAME<TAB>SQL` line of FILE,
/// written against the scoped relations with `$1` the group and `$2` the
/// context, explained as the restricted reader runs it; timings only.
async fn statements(
    url: &str,
    reader: &str,
    days: &str,
    file: &str,
) -> Result<(), mash_model::AppError> {
    use sqlx::Arguments;
    let store = HistoryStore::open_with_analytics(url, reader).await?;
    let nodes: Vec<String> = ["ares", "dev-macbook", "personal-macbook", "xenia"]
        .into_iter()
        .map(str::to_owned)
        .collect();
    let days: i64 = days.parse().unwrap_or(0);
    let selection =
        (days > 0).then(|| serde_json::json!({"start": END_MS - days * DAY, "end": END_MS}));
    let context = serde_json::json!({"nodes": nodes, "selection": selection});
    let scope = include_str!("../src/history/analytics/scope.sql");
    let text = std::fs::read_to_string(file).expect("statements file");
    for line in text.lines().filter(|line| !line.trim().is_empty()) {
        let (name, body) = line.split_once('\t').expect("NAME<TAB>SQL");
        let mut arguments = sqlx::postgres::PgArguments::default();
        arguments.add("bench").expect("bind");
        arguments.add(sqlx::types::Json(&context)).expect("bind");
        let sql = format!("EXPLAIN (ANALYZE, COSTS OFF) {scope} {body}");
        let mut session = store.analytics_session("bench", &nodes, 120_000).await?;
        if std::env::var_os("NO_NESTLOOP").is_some() {
            sqlx::query("SELECT set_config('enable_nestloop','off',true)")
                .execute(session.connection())
                .await
                .expect("setting");
        }
        let rows: Vec<String> = sqlx::query_scalar_with(sqlx::AssertSqlSafe(sql), arguments)
            .fetch_all(session.connection())
            .await
            .expect("explain");
        let time = rows
            .iter()
            .find(|row| row.starts_with("Execution Time"))
            .cloned()
            .unwrap_or_default();
        println!("{name}\t{time}");
        session.finish().await?;
    }
    Ok(())
}
