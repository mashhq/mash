//! Typed references, read-only: one chat's pull requests, issues, commits and
//! files beside its transcript, and every chat that touched one of them. Both
//! relay to the service with this machine's credential; keys are masked here
//! under this machine's output policy, as chapters are.
use std::sync::Arc;

use aide::axum::ApiRouter;
use axum::extract::{Query, State};
use axum::response::{IntoResponse, Response};
use mash_app::chat_catalog::{self, Direction, Page, Sort};
use mash_app::shared::protocol::references::{self, ChatReferences};
use mash_model::AppError;
use mash_model::references::Kind;

use super::{Dash, Operation, Request, core};

pub(super) fn routes(router: ApiRouter<Arc<Dash>>) -> ApiRouter<Arc<Dash>> {
    use super::contract::reads;
    use aide::axum::routing::get_with;
    router
        .api_route(
            "/api/references",
            get_with(
                chat,
                reads::<ChatReferences>(
                    "/api/references",
                    "The pull requests, issues, commits and files one chat made, edited, read or mentioned, in the order its evidence appears.",
                ),
            ),
        )
        .api_route(
            "/api/reference",
            get_with(
                touched,
                reads::<Page>(
                    "/api/reference",
                    "Every chat that touched one pull request, issue, commit or file, oldest first, each with its matching references.",
                ),
            ),
        )
}

#[derive(serde::Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
struct ReferencesParams {
    id: String,
    node: String,
}

async fn chat(State(state): State<Arc<Dash>>, Query(params): Query<ReferencesParams>) -> Response {
    answer(read_chat(&state, params).await)
}

async fn read_chat(state: &Dash, params: ReferencesParams) -> Result<ChatReferences, AppError> {
    let path = state.paths.config.clone();
    let config = tokio::task::spawn_blocking(move || mash_app::config::load(path.as_deref()))
        .await
        .map_err(|_| AppError::internal("configuration loading stopped"))??;
    let server = config.shared.as_ref().ok_or_else(|| {
        AppError::configuration("No Mash service is configured. Run `mash init`.")
    })?;
    let node_id = if params.node.is_empty() {
        server.node_id.clone()
    } else {
        params.node
    };
    let mut found = mash_app::shared::references(
        server,
        &references::Request {
            node_id,
            chat_id: params.id,
        },
    )
    .await?;
    let output = config.redaction.output();
    for reference in &mut found.references {
        reference.repository = output.text(&reference.repository);
        reference.key = output.text(&reference.key);
    }
    Ok(found)
}

#[derive(serde::Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
struct ReferenceParams {
    kind: Kind,
    /// A GitHub `owner/repo#number` or URL, a 7–40 hex commit prefix, or a
    /// whole file path suffix.
    key: String,
    #[serde(default)]
    offset: usize,
}

/// Chats per page of a reference's chats.
const PAGE: usize = 100;

async fn touched(
    State(state): State<Arc<Dash>>,
    Query(params): Query<ReferenceParams>,
) -> Response {
    answer(read_touched(&state, params).await)
}

async fn read_touched(state: &Dash, params: ReferenceParams) -> Result<Page, AppError> {
    let input = chat_catalog::Request {
        reference_kind: Some(params.kind),
        reference_key: Some(params.key),
        sort: Sort::CreatedAt,
        direction: Direction::Asc,
        limit: PAGE,
        offset: params.offset,
        ..Default::default()
    };
    let response = core::execute(Request {
        paths: state.paths.clone(),
        operation: Operation::ListChats {
            input: Box::new(input),
            diagnostics: false,
        },
    })
    .await?;
    let core::Response::ListChats(listed) = response else {
        return Err(AppError::internal("unexpected chat list answer"));
    };
    let chats = listed
        .chats
        .into_iter()
        .map(|row| {
            let mut chat = row.chat;
            // A list shows a title's first line, as the catalogue does.
            if let Some(title) = &mut chat.metadata.title {
                chat_catalog::headline(title);
            }
            chat
        })
        .collect();
    Ok(Page {
        chats,
        next_offset: listed.next_offset,
    })
}

fn answer<T: serde::Serialize>(result: Result<T, AppError>) -> Response {
    match result {
        Ok(value) => axum::Json(value).into_response(),
        Err(error) => super::json_result(Err(error)),
    }
}

#[cfg(test)]
mod tests;
