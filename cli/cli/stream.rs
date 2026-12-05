//! Released Raycast JSON-lines contract over one service search.
use super::{Cli, Command, Response};
use crate::AppError;
use std::io::Write;

#[derive(serde::Serialize)]
struct Update {
    query: String,
    local_node: String,
    results: Vec<serde_json::Value>,
    sources: Vec<Source>,
    done: bool,
}

#[derive(serde::Serialize)]
struct Source {
    label: &'static str,
    state: &'static str,
    count: usize,
    elapsed_ms: u64,
}

pub(super) async fn run(mut cli: Cli) -> Result<Response, AppError> {
    let configuration = crate::config::load(cli.config.as_deref())?;
    let server = configuration
        .shared
        .ok_or_else(|| AppError::configuration("configure a Mash service in [server]"))?;
    let Command::Search {
        query,
        filters,
        scope,
        ..
    } = &mut cli.command
    else {
        return Err(AppError::internal("stream runs only for search"));
    };
    match scope.as_str() {
        "all" => {}
        "local" => filters.node = vec![server.node_id.clone()],
        other => match other.strip_prefix("node:") {
            Some(node) if !node.is_empty() => filters.node = vec![node.to_owned()],
            _ => return Err(AppError::usage("--scope is local, all or node:<machine>")),
        },
    }
    let query = query.clone();
    let started = std::time::Instant::now();
    let response = crate::core::execute(cli.into_request()?).await?;
    let mut value = crate::core::output::serialize(&response, crate::core::output::Detail::Compact)
        .map_err(|error| AppError::internal(format!("encode search result: {error}")))?;
    let results = serde_json::from_value::<Vec<serde_json::Value>>(value["results"].take())
        .map_err(|_| AppError::internal("search did not return results"))?;
    let count = results.len();
    let update = Update {
        query,
        local_node: server.node_id,
        results,
        sources: vec![Source {
            label: "Mash service",
            state: "done",
            count,
            elapsed_ms: mash_model::progress::milliseconds(started),
        }],
        done: true,
    };
    let mut out = std::io::stdout().lock();
    serde_json::to_writer(&mut out, &update)
        .map_err(|error| AppError::internal(format!("write search result: {error}")))?;
    out.write_all(b"\n")
        .and_then(|()| out.flush())
        .map_err(AppError::io)?;
    Ok(Response::Streamed {
        results: u64::try_from(count).unwrap_or(u64::MAX),
    })
}
