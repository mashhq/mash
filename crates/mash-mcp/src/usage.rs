//! Recording each MCP tool call in the usage log, once, around the SDK's own
//! dispatch: the tool's name and arguments as the client sent them, the
//! client's name and version from its `initialize` handshake, how the call
//! ended, references to what it returned, and what the core noted while it
//! served the call. One stdio session is one process, so the process start
//! names the connection, and the agent's own session ID comes from the
//! environment the agent started it in.
use std::future::Future;
use std::sync::OnceLock;

use mash_app::core::Paths;
use mash_app::usage::{self, Outcome, Started, Surface};
use rmcp::model::{CallToolRequestParams, CallToolResponse, ContentBlock};

/// This connection's ID, the same for every call it serves.
fn session() -> &'static str {
    static SESSION: OnceLock<String> = OnceLock::new();
    SESSION.get_or_init(|| {
        let started = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |since| since.as_millis());
        format!("mcp-{}-{started}", std::process::id())
    })
}

pub(crate) async fn recorded<F, Fut>(
    paths: &Paths,
    request: CallToolRequestParams,
    context: rmcp::service::RequestContext<rmcp::RoleServer>,
    call: F,
) -> Result<CallToolResponse, rmcp::ErrorData>
where
    F: FnOnce(CallToolRequestParams, rmcp::service::RequestContext<rmcp::RoleServer>) -> Fut,
    Fut: Future<Output = Result<CallToolResponse, rmcp::ErrorData>>,
{
    let started = Started::now();
    let tool = request.name.to_string();
    // The question and prior turns contain conversation history, not tool diagnostics.
    let arguments = if tool == "ask_mashy" {
        serde_json::Value::Object(serde_json::Map::new())
    } else {
        serde_json::Value::Object(request.arguments.clone().unwrap_or_default())
    };
    let client = context.peer.peer_info().map(|info| {
        (
            info.client_info.name.clone(),
            info.client_info.version.clone(),
        )
    });
    // The service's usage log names the client as its handshake did.
    usage::name_caller(Surface::Mcp, client.clone());
    let trace = usage::Trace::default();
    let response = trace.scope(call(request, context)).await;
    let mut row = started.call(Surface::Mcp, &tool, arguments);
    row.traced(&trace);
    row.caller_session = usage::caller_session_from_environment();
    if let Some((name, version)) = client {
        row.client = Some(name);
        row.client_version = Some(version);
    }
    row.session = Some(session().to_owned());
    match &response {
        Ok(CallToolResponse::Complete(result)) => {
            let texts = result.content.iter().filter_map(ContentBlock::as_text);
            row.response_bytes = Some(texts.map(|text| text.text.len() as u64).sum());
            let first = result
                .content
                .iter()
                .find_map(ContentBlock::as_text)
                .map(|text| text.text.as_str());
            if result.is_error == Some(true) {
                row.outcome = Outcome::Error;
                failed(&mut row, first);
            } else {
                row.result_count = result.structured_content.as_ref().and_then(listed);
                // The writer reads what the call returned from this, off the
                // client's path; the text itself is never stored.
                row.response = result.structured_content.clone().map(usage::Returned::Json);
            }
        }
        Ok(_) => {}
        Err(error) => {
            row.outcome = Outcome::Error;
            row.error_message = Some(error.message.to_string());
        }
    }
    if let Ok(configuration) = paths.configuration() {
        usage::record(&configuration, row);
    }
    response
}

/// A failed tool result is Mash's JSON error; take its kind and message, or
/// the text as the message when it is not JSON.
fn failed(row: &mut usage::Call, text: Option<&str>) {
    let Some(text) = text else {
        return;
    };
    let parsed: Option<serde_json::Value> = serde_json::from_str(text).ok();
    let error = parsed.as_ref().and_then(|value| value.get("error"));
    row.error_kind = error
        .and_then(|error| error.get("kind"))
        .and_then(serde_json::Value::as_str)
        .map(str::to_owned);
    row.error_message = Some(
        error
            .and_then(|error| error.get("message"))
            .and_then(serde_json::Value::as_str)
            .unwrap_or(text)
            .to_owned(),
    );
}

/// How many results a tool's answer lists, counted as the CLI and the
/// dashboard count them: the length of its `results`, `chats` or `records`.
/// Other tools list nothing and have no count.
fn listed(answer: &serde_json::Value) -> Option<u64> {
    ["results", "chats", "records"]
        .iter()
        .find_map(|key| answer.get(key)?.as_array())
        .and_then(|list| u64::try_from(list.len()).ok())
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_listing_answer_is_counted_like_the_cli_counts_it() {
        let count = |answer| super::listed(&answer);
        assert_eq!(count(serde_json::json!({"results": [1, 2, 3]})), Some(3));
        assert_eq!(
            count(serde_json::json!({"chats": [], "next_offset": null})),
            Some(0)
        );
        assert_eq!(
            count(serde_json::json!({"records": [{"id": "r"}]})),
            Some(1)
        );
        assert_eq!(count(serde_json::json!({"status": "ready"})), None);
    }
}
