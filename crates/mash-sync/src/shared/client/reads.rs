//! The typed endpoints that read history, records and the group's state,
//! and forget, over the transport in the parent module.
use super::{Endpoint, get, post, request, request_with_token, response, window};
use crate::shared::{Freshness, protocol};
use crate::{AppError, config::SharedConfig};

pub async fn freshness(config: &SharedConfig) -> Result<Freshness, AppError> {
    get(config, Endpoint::Freshness).await
}

pub async fn coverage(
    config: &SharedConfig,
    request: &protocol::coverage::Request,
) -> Result<Vec<protocol::coverage::Member>, AppError> {
    post(config, Endpoint::Coverage, request).await
}

/// Group-wide duplicate-history report keyed by canonical fingerprints.
pub async fn fingerprints(
    config: &SharedConfig,
) -> Result<crate::shared::FingerprintReport, AppError> {
    get(config, Endpoint::Fingerprints).await
}

pub async fn list_records(
    config: &SharedConfig,
    input: &crate::records::List,
) -> Result<crate::records::Page, AppError> {
    post(config, Endpoint::Records, input).await
}

pub async fn get_record(
    config: &SharedConfig,
    input: &crate::records::Get,
) -> Result<crate::records::Record, AppError> {
    post(config, Endpoint::Record, input).await
}

pub async fn list_chats(
    config: &SharedConfig,
    input: &crate::chat_catalog::Request,
) -> Result<crate::chat_catalog::Page, AppError> {
    input.validate()?;
    post(config, Endpoint::Chats, input).await
}
/// Opens the stream of `change` events for this node's group. The caller
/// reads it and reconnects; nothing here retries.
pub async fn events(config: &SharedConfig) -> Result<reqwest::Response, AppError> {
    let response = request(config, reqwest::Method::GET, Endpoint::Events)?
        .send()
        .await
        .map_err(|_| AppError::shared("could not reach the Mash service for live changes"))?;
    window::check(&response)?;
    if response.status().is_success() {
        Ok(response)
    } else {
        Err(AppError::shared("the Mash service offers no live changes"))
    }
}

pub async fn catalog(config: &SharedConfig) -> Result<Vec<crate::chat_catalog::Chat>, AppError> {
    get(config, Endpoint::Catalog).await
}

pub async fn chat_page(
    config: &SharedConfig,
    input: &protocol::ChatPage,
) -> Result<protocol::HistoryWindow, AppError> {
    post(config, Endpoint::ChatPage, input).await
}

pub async fn chapters(
    config: &SharedConfig,
    input: &protocol::chapters::Chapters,
) -> Result<protocol::chapters::ChatChapters, AppError> {
    post(config, Endpoint::Chapters, input).await
}

/// Keep the summary and chapter names Mashy wrote for a chat.
pub async fn keep_chapter_names(
    config: &SharedConfig,
    input: &protocol::chapters::ChapterNames,
) -> Result<protocol::chapters::ChatChapters, AppError> {
    post(config, Endpoint::ChapterNames, input).await
}
/// One chat's typed references, in the order their evidence appears.
pub async fn references(
    config: &SharedConfig,
    input: &protocol::references::Request,
) -> Result<protocol::references::ChatReferences, AppError> {
    post(config, Endpoint::References, input).await
}
pub async fn view(
    config: &SharedConfig,
    node: &str,
    id: &str,
    context: u32,
) -> Result<protocol::HistoryWindow, AppError> {
    post(
        config,
        Endpoint::View,
        &protocol::View {
            node_id: node.to_owned(),
            id: id.to_owned(),
            context,
            content: crate::storage::MessageContent::Canonical,
        },
    )
    .await
}

#[derive(serde::Serialize)]
struct QueryBody<'a> {
    #[serde(skip_serializing_if = "Option::is_none")]
    node: Option<&'a str>,
    request: &'a crate::silver_query::Request,
}

/// Run a typed, read-only query against canonical history in the service.
pub async fn query(
    config: &SharedConfig,
    node: Option<&str>,
    request: &crate::silver_query::Request,
) -> Result<serde_json::Value, AppError> {
    let token = config.required_token()?;
    query_with_token(config, &token, node, request).await
}

pub async fn query_with_token(
    config: &SharedConfig,
    token: &str,
    node: Option<&str>,
    request: &crate::silver_query::Request,
) -> Result<serde_json::Value, AppError> {
    let builder = request_with_token(config, reqwest::Method::POST, Endpoint::Query, token)?
        .json(&QueryBody { node, request });
    response(builder, Endpoint::Query).await
}

pub async fn forget(
    config: &SharedConfig,
    request: &protocol::Forget,
) -> Result<protocol::ForgetResult, AppError> {
    post(config, Endpoint::Forget, request).await
}

/// Delete the service's usage log for this machine's group; answers how
/// many events went.
pub async fn clear_usage(config: &SharedConfig) -> Result<u64, AppError> {
    #[derive(serde::Deserialize)]
    struct Cleared {
        deleted: u64,
    }
    let cleared: Cleared = post(config, Endpoint::UsageClear, &serde_json::json!({})).await?;
    Ok(cleared.deleted)
}

/// Report an answered question to the service's usage log.
pub async fn log_question(
    config: &SharedConfig,
    log: &protocol::questions::QuestionLog,
) -> Result<(), AppError> {
    #[derive(serde::Deserialize)]
    struct Logged {}
    let _: Logged = post(config, Endpoint::UsageQuestion, log).await?;
    Ok(())
}

/// Report that the person said an answer was wrong.
pub async fn question_feedback(
    config: &SharedConfig,
    feedback: &protocol::questions::Feedback,
) -> Result<(), AppError> {
    #[derive(serde::Deserialize)]
    struct Logged {}
    let _: Logged = post(config, Endpoint::UsageQuestionFeedback, feedback).await?;
    Ok(())
}
