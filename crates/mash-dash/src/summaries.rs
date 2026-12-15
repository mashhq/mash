//! Summarize: one chat's summary and the names of its chapters, written
//! when the person presses Summarize on that chat.
//!
//! Where the Mash service annotates for the group, Summarize asks it to:
//! the service writes the chat's chapter notes, its annotation, summary and
//! titles in one run of that chat, with its own model service and within
//! the group's limits, and the page shows the rows that run kept, the same
//! ones "Notes on this chat" reads. Otherwise Mashy writes the summary and
//! names from chapter excerpts, as below.
//!
//! The chapters themselves are the service's, found without a model, and
//! their boundaries never change here. Pressing Summarize sends the
//! configured `[assistant]` service one bounded request with that chat's
//! chapter excerpts alone (each chapter's opening request and a few lines of
//! the dialogue after it, no tool activity, masked like every other output),
//! from this process and with the key kept here. Mash checks the reply as
//! untrusted text, allows one correction naming the fields that failed, and
//! keeps nothing that still fails; nothing is retried. What passes is kept by
//! the service as a derived cache with the boundaries of each chapter, so the
//! chat opens with it at once, `view` shows it, a chat that grows needs only
//! its changed chapters named, and forgetting the chat deletes it.
#[cfg(test)]
mod eval;
mod excerpts;
#[cfg(test)]
mod tests;
mod writing;

use crate::{AppError, Dash};
use axum::{
    Json,
    extract::{State, rejection::JsonRejection},
    response::Response,
};
use mash_app::core::{self, Operation};
use mash_app::shared::protocol::chapters::{ChapterName, ChapterNames, ChatChapters};
use std::collections::HashSet;
use std::sync::{Arc, LazyLock, Mutex};

/// Chats Mashy is summarizing now, by machine and chat: one at a time each.
static SUMMARIZING: LazyLock<Mutex<HashSet<(String, String)>>> =
    LazyLock::new(|| Mutex::new(HashSet::new()));

pub(super) fn routes(router: aide::axum::ApiRouter<Arc<Dash>>) -> aide::axum::ApiRouter<Arc<Dash>> {
    use crate::contract::changes;
    router.api_route(
        "/api/chapters/summarize",
        aide::axum::routing::post_with(
            summarize_route,
            changes::<ChatChapters>(
                "/api/chapters/summarize",
                "Write the chat's summary and a title and one-line description for each of its chapters, and keep them; answers with the chapters as they are then. Where the service annotates for the group, its annotation of this chat writes them from the chapters' notes; otherwise Mashy writes them from the chapter excerpts in one request, one correction, never retried. Needs Mashy on or the service's annotation.",
            ),
        ),
    )
}

/// The chat to summarize.
#[derive(serde::Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(rename = "SummarizeRequest")]
struct Summarize {
    id: String,
    #[serde(default)]
    node: Option<String>,
}

async fn summarize_route(
    State(state): State<Arc<Dash>>,
    input: Result<Json<Summarize>, JsonRejection>,
) -> Response {
    let Ok(Json(request)) = input else {
        return crate::json_result(Err(AppError::usage("name the chat to summarize")));
    };
    if request.id.is_empty() || request.id.len() > 4096 {
        return crate::json_result(Err(AppError::usage("name the chat to summarize")));
    }
    // Finish and keep the summary even if the page that asked goes away.
    let work = tokio::spawn(async move { summarize(&state, request.id, request.node).await });
    let result = work
        .await
        .unwrap_or_else(|_| Err(AppError::internal("the summary stopped unexpectedly")));
    crate::json_result(result.map(core::Response::Chapters))
}

/// Holds a chat's place among those being summarized until it is done.
struct Turn((String, String));

impl Turn {
    fn take(key: (String, String)) -> Result<Self, AppError> {
        let mut busy = SUMMARIZING
            .lock()
            .map_err(|_| AppError::internal("summaries lock"))?;
        if !busy.insert(key.clone()) {
            return Err(AppError::usage("Mashy is already summarizing this chat."));
        }
        Ok(Self(key))
    }
}

impl Drop for Turn {
    fn drop(&mut self) {
        if let Ok(mut busy) = SUMMARIZING.lock() {
            busy.remove(&self.0);
        }
    }
}

/// Name what is not yet named and keep it with the summary.
async fn summarize(
    state: &Dash,
    chat: String,
    node: Option<String>,
) -> Result<ChatChapters, AppError> {
    let node = node.filter(|node| !node.is_empty());
    let _turn = Turn::take((node.clone().unwrap_or_default(), chat.clone()))?;
    if annotating(state).await {
        return match crate::annotations::relay(
            state,
            mash_app::core::annotations::Request::Summarize(
                mash_app::shared::protocol::annotations::ChatRequest {
                    node_id: node.unwrap_or_default(),
                    chat_id: chat,
                },
            ),
        )
        .await?
        {
            mash_app::core::annotations::Response::Chapters(chapters) => Ok(chapters),
            _ => Err(AppError::internal("unexpected summarize answer")),
        };
    }
    let (_, assistant, token) = crate::insights::assistant(state).await?;
    let found = chapters(state, &chat, node.clone()).await?;
    if found.chapters.is_empty() {
        return Err(AppError::usage(
            "This chat has no chapters to summarize, so Mashy was not asked.",
        ));
    }
    if found.summary.is_some() && found.chapters.iter().all(|chapter| chapter.title.is_some()) {
        return Ok(found);
    }
    let excerpts = excerpts::read(state, &chat, node.clone(), &found).await?;
    let _permit = state
        .questions
        .acquire()
        .await
        .map_err(|_| AppError::internal("the model queue closed"))?;
    let written = writing::write(&assistant, &token, &found, &excerpts).await?;
    let names = found
        .chapters
        .iter()
        .zip(written.titles)
        .map(|(chapter, (title, description))| ChapterName {
            message_id: chapter.message_id.clone(),
            last_ordinal: chapter.last_ordinal,
            messages: chapter.messages,
            title,
            description,
        })
        .collect();
    let kept = core::execute(core::Request {
        paths: state.paths.clone(),
        operation: Operation::KeepChapterNames(ChapterNames {
            node_id: node.unwrap_or_default(),
            chat_id: chat,
            summary: written.summary,
            chapters: names,
        }),
    })
    .await?;
    match kept {
        core::Response::Chapters(chapters) => Ok(chapters),
        _ => Err(AppError::internal("unexpected chapters answer")),
    }
}

/// Whether the service annotates for this group, so Summarize is its work.
async fn annotating(state: &Dash) -> bool {
    matches!(
        crate::annotations::relay(state, mash_app::core::annotations::Request::Status).await,
        Ok(mash_app::core::annotations::Response::Run(status)) if status.enabled
    )
}

async fn chapters(
    state: &Dash,
    chat: &str,
    node: Option<String>,
) -> Result<ChatChapters, AppError> {
    match core::execute(core::Request {
        paths: state.paths.clone(),
        operation: Operation::Chapters {
            chat_id: chat.to_owned(),
            node,
        },
    })
    .await?
    {
        core::Response::Chapters(chapters) => Ok(chapters),
        _ => Err(AppError::internal("unexpected chapters answer")),
    }
}
