//! Ansible invokes this concrete RMCP client for read-only checks or explicit refresh.
use crate::{readiness, report};

use clap::{Parser, ValueEnum};
use report::Report;
use rmcp::{
    ClientHandler, ServiceExt,
    model::{CallToolRequestParams, CallToolResult, ProgressNotificationParam, RequestMetaObject},
    service::{NotificationContext, RoleClient},
    transport::TokioChildProcess,
};
use serde::Serialize;
use std::{io::Write, path::PathBuf, sync::Arc};
use tokio::sync::Mutex;

#[derive(Parser)]
pub(crate) struct Arguments {
    #[arg(long)]
    repository: PathBuf,
    #[arg(long)]
    output: PathBuf,
    #[arg(long)]
    progress: PathBuf,
    #[arg(long, value_enum)]
    mode: Mode,
    #[arg(long)]
    shared: bool,
    /// Reparse every source after an interpretation upgrade, including old history.
    #[arg(long)]
    all_history: bool,
    /// Trusted inventory's MCP command, executed directly without a shell.
    #[arg(last = true, required = true, num_args = 1..)]
    command: Vec<std::ffi::OsString>,
}

#[derive(Clone, Copy, PartialEq, Eq, ValueEnum)]
enum Mode {
    Check,
    Sync,
    /// Ask the machine to examine itself and report what it found. Reads only.
    Doctor,
}

#[derive(Serialize)]
struct Help<'a> {
    tool: &'static str,
    expected_contract: &'a str,
}
#[derive(Serialize)]
struct Status {
    shared: bool,
    detail: Detail,
}
#[derive(Serialize)]
#[serde(rename_all = "lowercase")]
enum Detail {
    Extended,
}
#[derive(Serialize)]
struct Index {
    all_history: bool,
}
#[derive(Clone, Copy, Serialize)]
#[serde(rename_all = "kebab-case")]
enum Intent {
    ExactMention,
    RelatedDiscussion,
}
#[derive(Serialize)]
#[serde(rename_all = "lowercase")]
enum Unit {
    Messages,
}
#[derive(Serialize)]
struct Search {
    query: &'static str,
    intent: Intent,
    unit: Unit,
    limit: usize,
    chat: [&'static str; 1],
    shared: bool,
    local: bool,
}

fn request(name: &'static str, input: &impl Serialize) -> Result<CallToolRequestParams, String> {
    let serde_json::Value::Object(arguments) =
        serde_json::to_value(input).map_err(|_| "cannot encode Mash request")?
    else {
        return Err("invalid request arguments".into());
    };
    Ok(CallToolRequestParams::new(name).with_arguments(arguments))
}

struct Progress {
    output: PathBuf,
    report: Arc<Mutex<report::Report>>,
}

impl ClientHandler for Progress {
    async fn on_progress(
        &self,
        progress: ProgressNotificationParam,
        _context: NotificationContext<RoleClient>,
    ) {
        let mut report = self.report.lock().await;
        report.progress = Some(progress);
        let _ = write_report(&self.output, &report);
    }
}

/// How long an index request waits for another Mash operation to finish.
const BUSY_WAITS: u32 = 60;
const BUSY_WAIT: std::time::Duration = std::time::Duration::from_secs(10);
/// A watcher's refresh after new messages takes under a minute on the
/// largest indexes here; two minutes covers one that has just restarted.
const READINESS_WAITS: u32 = 8;
const READINESS_WAIT: std::time::Duration = std::time::Duration::from_secs(15);

/// Whether Mash refused the call because another operation holds the index.
fn busy(result: &CallToolResult) -> bool {
    result.is_error == Some(true)
        && result
            .structured_content
            .as_ref()
            .and_then(|content| content.pointer("/error/kind"))
            .and_then(serde_json::Value::as_str)
            == Some("index-busy")
}

async fn record(report: &Arc<Mutex<report::Report>>, result: CallToolResult) -> Result<(), String> {
    let failed = result.is_error == Some(true);
    report.lock().await.results.push(result);
    if failed {
        Err("Mash returned a tool error; inspect results".into())
    } else {
        Ok(())
    }
}

async fn check(
    arguments: &Arguments,
    report: Arc<Mutex<report::Report>>,
) -> Result<String, String> {
    if arguments.all_history && arguments.mode != Mode::Sync {
        return Err("--all-history requires --mode sync".into());
    }
    let expected = readiness::expected(&arguments.repository).await?;
    let mut command = tokio::process::Command::new(&arguments.command[0]);
    command
        .args(&arguments.command[1..])
        .current_dir(&arguments.repository)
        .kill_on_drop(true)
        .stderr(std::process::Stdio::null());
    let client = Progress {
        output: arguments.progress.clone(),
        report: report.clone(),
    };
    let transport =
        TokioChildProcess::new(command).map_err(|_| "cannot start inventory Mash MCP")?;
    let service = tokio::time::timeout(std::time::Duration::from_secs(60), client.serve(transport))
        .await
        .map_err(|_| "Mash MCP initialization timed out")?
        .map_err(|_| "Mash MCP initialization failed")?;
    let result = run(arguments, &report, &expected, &service).await;
    let _ = service.cancel().await;
    result
}

async fn run(
    arguments: &Arguments,
    report: &Arc<Mutex<report::Report>>,
    expected: &readiness::Stamp,
    service: &rmcp::service::Peer<RoleClient>,
) -> Result<String, String> {
    if arguments.mode == Mode::Doctor {
        return doctor(report, expected, service).await;
    }
    let tools = service
        .list_all_tools()
        .await
        .map_err(|_| "cannot discover installed Mash tools")?;
    for name in ["help", "list_chats", "search", "view", "status"] {
        if !tools.iter().any(|tool| tool.name == name) {
            return Err(format!(
                "installed MCP lacks {name}; reconnect to the matching release"
            ));
        }
    }
    let result = service
        .call_tool(request(
            "help",
            &Help {
                tool: "search",
                expected_contract: &expected.contract_fingerprint,
            },
        )?)
        .await
        .map_err(|_| "Mash live contract request failed")?;
    let check = readiness::help(&result, expected);
    record(report, result).await?;
    check?;
    if arguments.mode != Mode::Check {
        let mut request = request(
            "index",
            &Index {
                all_history: arguments.all_history,
            },
        )?;
        let mut meta = RequestMetaObject::new();
        meta.insert("progressToken".into(), serde_json::json!("ansible-refresh"));
        request.meta = Some(meta);
        // A machine's own watcher may be indexing, most often right after an
        // installation restarted it. Mash then refuses this request without
        // starting anything, so asking again later repeats no work.
        let mut waits = 0;
        let result = loop {
            let result = service
                .call_tool(request.clone())
                .await
                .map_err(|_| "Mash index request failed")?;
            if !busy(&result) || waits == BUSY_WAITS {
                break result;
            }
            waits += 1;
            tokio::time::sleep(BUSY_WAIT).await;
        };
        record(report, result).await?;
    }
    let shared = arguments.shared;
    // A machine being written to is briefly behind its own history between
    // a pass that stored new messages and its watcher's search refresh. That
    // is not a failed installation, so while a watcher is running ask again
    // before reporting it; status is read-only, and the last answer is the
    // one recorded.
    let mut waits = 0;
    let (result, status) = loop {
        let result = service
            .call_tool(request(
                "status",
                &Status {
                    shared,
                    detail: Detail::Extended,
                },
            )?)
            .await
            .map_err(|_| "Mash readiness request failed")?;
        let status = readiness::status(&result, shared);
        if status.is_ok() || !readiness::refreshing(&result) || waits == READINESS_WAITS {
            break (result, status);
        }
        waits += 1;
        tokio::time::sleep(READINESS_WAIT).await;
    };
    record(report, result).await?;
    let status = status?;
    let mut intents = vec![Intent::ExactMention];
    if status.query_models == readiness::Models::Available {
        intents.push(Intent::RelatedDiscussion);
    }
    for intent in intents {
        let input = Search {
            query: "deployment health check",
            intent,
            unit: Unit::Messages,
            limit: 1,
            chat: ["mash-deployment-smoke-no-such-chat"],
            shared,
            local: !shared,
        };
        let result = service
            .call_tool(request("search", &input)?)
            .await
            .map_err(|_| "Mash smoke search request failed")?;
        let check = readiness::search(&result, shared);
        record(report, result).await?;
        check?;
    }
    Ok(status.summary(expected, shared))
}

fn write_report(path: &std::path::Path, report: &Report) -> Result<(), String> {
    let bytes = serde_json::to_vec(report).map_err(|_| "cannot encode probe report")?;
    let incoming = path.with_extension(format!("incoming.{}", std::process::id()));
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create(true).truncate(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    options
        .open(&incoming)
        .and_then(|mut file| file.write_all(&bytes))
        .map_err(|_| "cannot write private probe report")?;
    std::fs::rename(incoming, path).map_err(|_| "cannot publish probe report".into())
}

#[derive(serde::Deserialize)]
struct Examination {
    findings: Vec<report::Finding>,
}

fn problem(check: &str, summary: &str, repair: &str) -> report::Finding {
    report::Finding {
        check: check.to_owned(),
        state: report::Health::Problem,
        summary: summary.to_owned(),
        cause: None,
        repair: Some(repair.to_owned()),
    }
}

/// The machine's own examination, preceded by what only the controller can
/// tell: whether the build installed there is the one this checkout releases.
/// A machine too old to examine itself is reported as that, not as an error.
async fn doctor(
    report: &Arc<Mutex<report::Report>>,
    expected: &readiness::Stamp,
    service: &rmcp::service::Peer<RoleClient>,
) -> Result<String, String> {
    const REDEPLOY: &str = "Deploy the current release to this machine.";
    let mut findings = Vec::new();
    let help = service
        .call_tool(request(
            "help",
            &Help {
                tool: "search",
                expected_contract: &expected.contract_fingerprint,
            },
        )?)
        .await
        .map_err(|_| "Mash live contract request failed")?;
    if readiness::help(&help, expected).is_err() {
        findings.push(problem(
            "build",
            "The installed build or its contract differs from this controller's release.",
            REDEPLOY,
        ));
    }
    report.lock().await.results.push(help);
    let examined = service
        .call_tool(CallToolRequestParams::new("doctor"))
        .await
        .ok()
        .filter(|result| result.is_error != Some(true));
    match examined {
        Some(result) => {
            let examination: Examination = result
                .structured_content
                .clone()
                .and_then(|content| serde_json::from_value(content).ok())
                .ok_or("Mash doctor returned an incompatible report")?;
            findings.extend(examination.findings);
            report.lock().await.results.push(result);
        }
        None => findings.push(problem(
            "doctor",
            "The Mash installed here cannot examine itself: it predates `mash doctor`.",
            REDEPLOY,
        )),
    }
    let count = |state| findings.iter().filter(|f| f.state == state).count();
    let (problems, warnings) = (
        count(report::Health::Problem),
        count(report::Health::Warning),
    );
    let first = findings
        .iter()
        .find(|finding| finding.state == report::Health::Problem)
        .map(|finding| finding.summary.clone());
    report.lock().await.findings = findings;
    match first {
        Some(first) => Err(format!(
            "{problems} problems, {warnings} warnings. First: {first}"
        )),
        None => Ok(format!("No problems; {warnings} warnings")),
    }
}

pub(crate) async fn run_probe(arguments: Arguments) {
    let report = Arc::new(Mutex::new(report::Report::default()));
    let outcome = check(&arguments, report.clone()).await;
    let mut report = report.lock().await;
    report.state = if outcome.is_ok() {
        report::State::Succeeded
    } else {
        report::State::Failed
    };
    match outcome {
        Ok(summary) => report.summary = Some(summary),
        Err(error) => report.error = Some(error),
    }
    if let Err(error) = write_report(&arguments.output, &report) {
        eprintln!("{error}");
        std::process::exit(1);
    }
    // An examination that found problems has done its job: its findings are
    // the report, and the other machines are still to be examined.
    if report.state == report::State::Failed && arguments.mode != Mode::Doctor {
        eprintln!("Mash probe failed; inspect its private report");
        std::process::exit(1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_busy_index_is_worth_asking_again() {
        let refused = |kind: &str| {
            let mut result = CallToolResult::error(vec![]);
            result.structured_content = Some(serde_json::json!({ "error": { "kind": kind } }));
            result
        };
        assert!(busy(&refused("index-busy")));
        assert!(!busy(&refused("configuration")));
        assert!(!busy(&CallToolResult::success(vec![])));
    }

    #[tokio::test]
    async fn probe_all_history_requires_explicit_sync() {
        for mode in ["check", "doctor"] {
            let arguments = Arguments::try_parse_from([
                "probe",
                "--repository",
                ".",
                "--output",
                "unused",
                "--progress",
                "unused",
                "--mode",
                mode,
                "--all-history",
                "--",
                "nonexistent-mash",
            ])
            .unwrap();
            let error = check(&arguments, Arc::new(Mutex::new(Report::default())))
                .await
                .unwrap_err();
            assert_eq!(error, "--all-history requires --mode sync");
        }
        let input = request("index", &Index { all_history: true }).unwrap();
        assert_eq!(input.arguments.unwrap()["all_history"], true);
    }

    #[tokio::test]
    #[ignore = "requires MASH_TEST_CLI_BINARY with the current build and contract"]
    async fn probe_checks_without_ingestion_and_refreshes_only_when_requested() {
        let binary = std::env::var_os("MASH_TEST_CLI_BINARY").expect("built Mash CLI binary");
        let qdrant =
            std::env::var("MASH_TEST_QDRANT_URL").expect("disposable Qdrant HTTP endpoint");
        let qdrant_grpc =
            std::env::var("MASH_TEST_QDRANT_GRPC_URL").expect("disposable Qdrant gRPC endpoint");
        let directory = tempfile::tempdir().unwrap();
        let root = directory.path();
        let sources = root.join("history");
        std::fs::create_dir(&sources).unwrap();
        let config = root.join("node.toml");
        let database = root.join("silver.sqlite3");
        std::fs::write(&config, format!(
            "version=1\n[providers.claude-code]\nroots=[{}]\n[qdrant]\nurl={}\ngrpc_url={}\n[views.build]\nrepresentations='lexical-only'\n[views.query]\nintent='exact-mention'\n",
            serde_json::to_string(&sources).unwrap(),
            serde_json::to_string(&qdrant).unwrap(),
            serde_json::to_string(&qdrant_grpc).unwrap()
        )).unwrap();
        let mut arguments = Arguments {
            repository: PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../.."),
            output: root.join("report.json"),
            progress: root.join("progress.json"),
            mode: Mode::Check,
            shared: false,
            all_history: false,
            command: vec![
                binary,
                "mcp".into(),
                "--config".into(),
                config.into_os_string(),
                "--db".into(),
                database.clone().into_os_string(),
                "--models-dir".into(),
                root.join("missing-models").into_os_string(),
            ],
        };
        let report = || Arc::new(Mutex::new(Report::default()));
        assert!(check(&arguments, report()).await.is_err());
        assert!(!database.exists());
        for (file, text) in [
            ("one", "first deployment fixture"),
            ("two", "later fixture"),
        ] {
            std::fs::write(
                sources.join(format!("{file}.jsonl")),
                serde_json::to_vec(&serde_json::json!({
                    "type":"user", "sessionId":file, "uuid":file,
                    "message":{"role":"user","content":text}
                }))
                .unwrap(),
            )
            .unwrap();
            if database.exists() {
                let before = std::fs::read(&database).unwrap();
                arguments.mode = Mode::Check;
                check(&arguments, report()).await.unwrap();
                assert_eq!(std::fs::read(&database).unwrap(), before);
            }
            arguments.mode = Mode::Sync;
            let refreshed = report();
            check(&arguments, refreshed.clone()).await.unwrap();
            assert!(refreshed.lock().await.results.iter().any(|result| {
                result
                    .structured_content
                    .as_ref()
                    .is_some_and(|value| value["messages"] == if file == "one" { 1 } else { 2 })
            }));
        }
        // An examination reads only, and reports what the machine found.
        let before = std::fs::read(&database).unwrap();
        arguments.mode = Mode::Doctor;
        let examined = report();
        let summary = check(&arguments, examined.clone()).await.unwrap();
        assert!(summary.starts_with("No problems"), "{summary}");
        assert_eq!(std::fs::read(&database).unwrap(), before);
        let findings = examined.lock().await.findings.clone();
        assert!(
            findings
                .iter()
                .any(|f| f.check == "history" && f.state == report::Health::Ok)
        );
        assert!(findings.iter().all(|f| f.state != report::Health::Problem));
        assert!(!root.join("missing-models").exists());
    }
}
