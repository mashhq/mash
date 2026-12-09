//! Whether a built runtime works: one real round trip of the process
//! protocol over made-up history (`readiness/check.json`, never the user's), a
//! preview and a small theme fit, each answer read with the types Mash reads
//! the runtime's answers with. A runtime that starts and then answers in a
//! shape Mash cannot read fails here, not at the first analysis.
use super::super::children::PYTHON_VARIABLES;
use super::super::database::without_variables;
use super::environment::{executable, tail};
use crate::core::insights::analysis::{self, Action};
use serde::Deserialize;
use std::path::Path;
use std::process::Stdio;
use std::time::Duration;
use tokio::io::AsyncWriteExt;

/// Both requests together, the first start of the numerical libraries
/// included.
const CHECK: Duration = Duration::from_mins(2);
const FIXTURE: &str = include_str!("readiness/check.json");
/// The most of what the runtime wrote to its error output that a failure repeats.
const SAID: usize = 400;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Fixture {
    dataset: crate::analytics::Dataset,
    requests: Vec<analysis::Options>,
}

#[derive(Deserialize)]
struct Answer {
    ok: bool,
    #[serde(default)]
    result: Option<serde_json::Value>,
    #[serde(default)]
    error: Option<Refusal>,
}

#[derive(Deserialize)]
struct Refusal {
    code: String,
    message: String,
}

/// Check the runtime in `environment` within [`CHECK`]; an error says which
/// request failed and how.
pub(super) async fn check(environment: &Path) -> Result<(), String> {
    tokio::time::timeout(CHECK, answers(&executable(environment)))
        .await
        .unwrap_or_else(|_| {
            Err(format!(
                "it did not answer within {} minutes",
                CHECK.as_secs() / 60
            ))
        })
}

async fn answers(program: &Path) -> Result<(), String> {
    let fixture: Fixture = serde_json::from_str(FIXTURE)
        .map_err(|error| format!("its check could not be read ({error})"))?;
    for options in &fixture.requests {
        let what = match options.action {
            Action::Preview => "a preview",
            Action::Prepare => "a preparation",
            Action::Topics => "a theme fit",
            Action::Clusters => "a clustering",
            Action::Reflection | Action::ReflectionSave => "a reflection",
        };
        let request = serde_json::to_vec(&serde_json::json!({
            "operation": "analysis",
            "dataset": fixture.dataset,
            "request": options,
            "embedding_batch": null,
        }))
        .map_err(|error| format!("its check could not be written ({error})"))?;
        let output = exchange(program, &request)
            .await
            .map_err(|failed| format!("{what} failed: {failed}"))?;
        read(&output, options.action, &fixture.dataset.source_revision)
            .map_err(|failed| format!("{what} failed: {failed}"))?;
    }
    Ok(())
}

/// Run the runtime once on `request`, as the one-shot process protocol does.
async fn exchange(program: &Path, request: &[u8]) -> Result<Vec<u8>, String> {
    let mut command = tokio::process::Command::new(program);
    without_variables(&mut command, PYTHON_VARIABLES);
    let mut child = command
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true)
        .spawn()
        .map_err(|error| format!("the runtime could not be run ({error})"))?;
    if let Some(mut input) = child.stdin.take() {
        // A runtime that exits without reading says so through its status.
        let _ = input.write_all(request).await;
    }
    let output = child
        .wait_with_output()
        .await
        .map_err(|error| format!("the runtime could not be run ({error})"))?;
    if output.status.success() {
        return Ok(output.stdout);
    }
    let said = tail(&String::from_utf8_lossy(&output.stderr), SAID);
    Err(format!("the runtime exited with {}: {said}", output.status))
}

/// Read one answer with Mash's own types and check it answers `action`.
fn read(output: &[u8], action: Action, revision: &str) -> Result<(), String> {
    let answer: Answer = serde_json::from_slice(output)
        .map_err(|error| format!("its answer is not the protocol's ({error})"))?;
    let result = match answer {
        Answer {
            ok: true,
            result: Some(result),
            ..
        } => result,
        Answer {
            ok: false,
            error: Some(refusal),
            ..
        } => return Err(format!("{}: {}", refusal.code, refusal.message)),
        _ => return Err("its answer is not the protocol's".to_owned()),
    };
    let result: analysis::Result = serde_json::from_value(result)
        .map_err(|error| format!("Mash cannot read its answer ({error})"))?;
    let answered = match &result {
        analysis::Result::Preview {
            source_revision, ..
        } => action == Action::Preview && source_revision == revision,
        analysis::Result::Topics { provenance, .. } => {
            action == Action::Topics && provenance.source_revision == revision
        }
        _ => false,
    };
    if answered {
        Ok(())
    } else {
        Err("it answered a different request".to_owned())
    }
}
