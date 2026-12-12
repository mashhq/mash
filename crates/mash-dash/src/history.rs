//! History and read-only console routes backed by the application client.
use super::{
    Dash, Operation, Request, attachment, contract, core, json_result, open_in, references, search,
};
use axum::{
    extract::State,
    http::StatusCode,
    response::{IntoResponse, Response},
};
use mash_model::AppError;
use std::sync::Arc;

pub(super) fn routes(router: aide::axum::ApiRouter<Arc<Dash>>) -> aide::axum::ApiRouter<Arc<Dash>> {
    use aide::axum::routing::get_with;
    use contract::reads;
    references::routes(open_in::routes(search::routes(attachment::routes(router))))
        .api_route(
            "/api/health",
            get_with(
                health,
                reads::<Health>("/api/health", "The build this dashboard is running."),
            ),
        )
        .api_route(
            "/api/status",
            get_with(
                status,
                reads::<core::StatusResponse>(
                    "/api/status",
                    "Server readiness, pending uploads and resolved configuration.",
                ),
            ),
        )
        .api_route(
            "/api/chats",
            get_with(
                list_chats,
                reads::<core::DashboardCatalog>(
                    "/api/chats",
                    "Every chat's metadata, newest first.",
                ),
            ),
        )
        .api_route(
            "/api/view",
            get_with(
                view,
                reads::<core::ViewResponse>("/api/view", "The messages around one message."),
            ),
        )
        .api_route(
            "/api/chat",
            get_with(
                chat,
                reads::<core::ViewResponse>("/api/chat", "One page of a chat's messages."),
            ),
        )
        .api_route(
            "/api/chapters",
            get_with(
                chapters,
                reads::<mash_app::shared::protocol::chapters::ChatChapters>(
                    "/api/chapters",
                    "The places one chat moved on.",
                ),
            ),
        )
        .api_route(
            "/api/records",
            get_with(
                list_records,
                reads::<crate::records::Page>("/api/records", "Saved memories, newest first."),
            ),
        )
        .api_route(
            "/api/record",
            get_with(
                record,
                reads::<crate::records::Record>("/api/record", "One memory with its history."),
            ),
        )
        .api_route(
            "/api/console/tools",
            get_with(
                console_tools,
                reads::<crate::mcp::console::Catalogue>(
                    "/api/console/tools",
                    "The tools the MCP server offers, as an agent sees them.",
                ),
            ),
        )
        .api_route(
            "/api/console/call",
            get_with(
                console_call,
                reads::<crate::mcp::console::Answer>(
                    "/api/console/call",
                    "Run one read-only tool.",
                ),
            ),
        )
}

#[derive(serde::Serialize, schemars::JsonSchema)]
struct Health {
    build: &'static str,
}

async fn health() -> Response {
    axum::Json(Health {
        build: crate::build_revision(),
    })
    .into_response()
}

/// Server readiness and the resolved configuration, as `mash status` reports
/// them. Read-only: it names credential variables but never their values.
async fn status(State(state): State<Arc<Dash>>) -> Response {
    let request = Request {
        paths: state.paths.clone(),
        operation: Operation::Status {
            coverage: None,
            project: None,
        },
    };
    json_result(core::execute(request).await)
}

async fn list_chats(State(state): State<Arc<Dash>>) -> Response {
    let request = Request {
        paths: state.paths.clone(),
        operation: Operation::DashboardCatalog,
    };
    json_result(core::execute(request).await)
}

#[derive(serde::Deserialize, Default, schemars::JsonSchema)]
#[serde(default, deny_unknown_fields)]
struct RecordParams {
    q: Option<String>,
    kind: Option<crate::records::Kind>,
    state: Option<crate::records::Lifecycle>,
    review: Option<crate::records::Review>,
    chat: Option<String>,
    /// Comma-separated chat IDs, at most 50: the memories citing any of them.
    chats: String,
    /// With `q`: its words anywhere in the memory, best match first, each
    /// saying where it `matched`; otherwise the phrase in the statement.
    ranked: bool,
    node: Option<String>,
    /// The agent whose chat first supports the record.
    agent: Option<crate::provider::Provider>,
    /// A project's key: memories saved under any address or folder it is
    /// known by.
    project: Option<String>,
    /// Records that held at this time (Unix ms), replaced ones included.
    as_of: Option<i64>,
    offset: usize,
    /// Add each memory's `reads`: how often agents asked for it.
    reads: bool,
    /// A chat's ID: the memories its agent asked for or was given at its
    /// start, on any machine, with that chat's `reads`.
    recalled_in: Option<String>,
    /// The machine of the `recalled_in` chat.
    recalled_node: Option<String>,
}

async fn list_records(
    State(state): State<Arc<Dash>>,
    axum::extract::Query(params): axum::extract::Query<RecordParams>,
) -> Response {
    let chats = super::search::split(&params.chats);
    let operation = Operation::Records(crate::records::List {
        query: params.q.filter(|query| !query.trim().is_empty()),
        kind: params.kind,
        state: params.state,
        review: params.review,
        chat: params.chat,
        ranked: params.ranked,
        // One call covers a page of search results, whatever each chat saved,
        // or what one chat recalled.
        limit: Some(if chats.is_empty() && params.recalled_in.is_none() {
            20
        } else {
            100
        }),
        chats,
        node_id: params.node,
        agent: params.agent,
        as_of: params.as_of,
        offset: params.offset,
        // A chat's recalled memories come with how each reached it.
        reads: params.reads || params.recalled_in.is_some(),
        recalled_in: params.recalled_in.map(|chat| crate::records::Recalled {
            chat,
            node_id: params.recalled_node,
        }),
        include_inactive: true,
        scope: params.project.as_deref().and_then(project_scope),
        ..Default::default()
    });
    json_result(with_icons(&state, operation).await)
}

/// The scope a project's key names: its repository address, or its folder.
/// The service treats a scope as its whole project.
fn project_scope(key: &str) -> Option<crate::records::Scope> {
    let key = crate::projects::Key::of_label(key)?;
    Some(match key.kind {
        crate::projects::Kind::Repository => crate::records::Scope::Repository {
            identity: key.value,
        },
        crate::projects::Kind::Folder => crate::records::Scope::LocalProject { path: key.value },
    })
}

/// A read of records, each with the topic icon the dashboard draws it with.
async fn with_icons(state: &Dash, operation: Operation) -> Result<core::Response, crate::AppError> {
    let request = Request {
        paths: state.paths.clone(),
        operation,
    };
    let mut response = core::execute(request).await?;
    let mut records: Vec<&mut crate::records::Record> = match &mut response {
        core::Response::Records(page) => page.records.iter_mut().collect(),
        core::Response::Record(record) => vec![record],
        core::Response::RecordQueue(queue) => {
            let entries = queue.items.iter_mut().flat_map(|item| &mut item.records);
            entries.map(|entry| &mut entry.record).collect()
        }
        _ => Vec::new(),
    };
    core::icons::draw(&state.paths, &mut records).await;
    Ok(response)
}

#[derive(serde::Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
struct RecordDetailParams {
    id: String,
    node: Option<String>,
    before_revision: Option<i64>,
    #[serde(default)]
    link_offset: usize,
}

async fn record(
    State(state): State<Arc<Dash>>,
    axum::extract::Query(params): axum::extract::Query<RecordDetailParams>,
) -> Response {
    let operation = Operation::Record(crate::records::Get {
        id: params.id,
        node_id: params.node,
        history: true,
        before_revision: params.before_revision,
        link_offset: params.link_offset,
        // The page says how often agents asked for the memory.
        reads: true,
        ..Default::default()
    });
    json_result(with_icons(&state, operation).await)
}

#[derive(serde::Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
struct ViewParams {
    id: String,
    #[serde(default)]
    context: Option<u32>,
    node: Option<String>,
}

/// Messages on each side of the anchor; chunked chat reads are tracked in mash-twg6.
const MAX_VIEW_CONTEXT: u32 = 500;

async fn view(
    State(state): State<Arc<Dash>>,
    axum::extract::Query(params): axum::extract::Query<ViewParams>,
) -> Response {
    let operation = Operation::ChatContext {
        id: params.id,
        context: params.context.unwrap_or(50).min(MAX_VIEW_CONTEXT),
        node: params.node,
    };
    json_result(
        core::execute(Request {
            paths: state.paths.clone(),
            operation,
        })
        .await,
    )
}

#[derive(serde::Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
struct ChatParams {
    id: String,
    #[serde(default)]
    offset: u32,
    #[serde(default)]
    limit: Option<u32>,
    node: Option<String>,
}

/// Messages per page of a chat; whole small chats fit in one.
const MAX_CHAT_PAGE: u32 = 500;

async fn chat(
    State(state): State<Arc<Dash>>,
    axum::extract::Query(params): axum::extract::Query<ChatParams>,
) -> Response {
    let operation = Operation::ChatMessages {
        chat_id: params.id,
        offset: params.offset,
        node: params.node,
        limit: params
            .limit
            .unwrap_or(MAX_CHAT_PAGE)
            .clamp(1, MAX_CHAT_PAGE),
    };
    json_result(
        core::execute(Request {
            paths: state.paths.clone(),
            operation,
        })
        .await,
    )
}

#[derive(serde::Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
struct ChaptersParams {
    id: String,
    node: Option<String>,
}

async fn chapters(
    State(state): State<Arc<Dash>>,
    axum::extract::Query(params): axum::extract::Query<ChaptersParams>,
) -> Response {
    json_result(
        core::execute(Request {
            paths: state.paths.clone(),
            operation: Operation::Chapters {
                chat_id: params.id,
                node: params.node,
            },
        })
        .await,
    )
}

async fn console_tools() -> Response {
    match crate::mcp::console::Console::catalogue() {
        Ok(catalogue) => axum::Json(catalogue).into_response(),
        Err(error) => (StatusCode::INTERNAL_SERVER_ERROR, axum::Json(error)).into_response(),
    }
}

#[derive(serde::Deserialize, schemars::JsonSchema)]
struct ConsoleCall {
    name: String,
    /// The tool's arguments as a JSON object; absent means none.
    arguments: Option<String>,
}

/// Runs one read-only tool. A GET like every other history route: the console
/// refuses tools that change data, so nothing here writes.
async fn console_call(
    State(state): State<Arc<Dash>>,
    axum::extract::Query(call): axum::extract::Query<ConsoleCall>,
) -> Response {
    let arguments = match call.arguments.as_deref().filter(|text| !text.is_empty()) {
        None => serde_json::Map::new(),
        Some(text) => match serde_json::from_str(text) {
            Ok(serde_json::Value::Object(arguments)) => arguments,
            _ => {
                return (
                    StatusCode::BAD_REQUEST,
                    axum::Json(AppError::usage("arguments must be a JSON object")),
                )
                    .into_response();
            }
        },
    };
    match state.console.call(&call.name, arguments).await {
        Ok(reply) => axum::Json(reply).into_response(),
        Err(error) => (StatusCode::INTERNAL_SERVER_ERROR, axum::Json(error)).into_response(),
    }
}
