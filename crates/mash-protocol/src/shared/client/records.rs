//! Typed memory operations against the canonical service.
use super::{Endpoint, post};
use crate::{AppError, config::SharedConfig, records};

pub async fn mutate(
    config: &SharedConfig,
    request: &records::Mutation,
) -> Result<records::Receipt, AppError> {
    post(config, Endpoint::RecordMutate, request).await
}

#[derive(Debug, serde::Serialize, serde::Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Capture {
    pub policy: records::capture::Policy,
    pub request: records::capture::Request,
}

pub async fn capture(
    config: &SharedConfig,
    policy: &records::capture::Policy,
    request: &records::capture::Request,
) -> Result<records::capture::Response, AppError> {
    post(
        config,
        Endpoint::RecordCapture,
        &Capture {
            policy: policy.clone(),
            request: request.clone(),
        },
    )
    .await
}

pub async fn matches(
    config: &SharedConfig,
    request: &records::matches::Request,
) -> Result<records::matches::Response, AppError> {
    post(config, Endpoint::RecordMatches, request).await
}

pub async fn extraction(
    config: &SharedConfig,
    request: &records::extraction::Inspect,
) -> Result<records::extraction::State, AppError> {
    post(config, Endpoint::RecordExtraction, request).await
}

pub async fn extract(
    config: &SharedConfig,
    request: &records::extraction::Request,
) -> Result<records::extraction::Result, AppError> {
    post(config, Endpoint::RecordExtract, request).await
}

pub async fn recall(
    config: &SharedConfig,
    request: &records::recall::Request,
) -> Result<records::recall::Response, AppError> {
    post(config, Endpoint::RecordRecall, request).await
}

/// The records that need the person, across the group's machines.
pub async fn queue(
    config: &SharedConfig,
    request: &records::queue::Request,
) -> Result<records::queue::Response, AppError> {
    post(config, Endpoint::RecordQueue, request).await
}

/// The person's decision about a record on any machine of the group.
pub async fn review(
    config: &SharedConfig,
    request: &records::review::Request,
) -> Result<records::Receipt, AppError> {
    post(config, Endpoint::RecordReview, request).await
}

/// Preview a move of records to another scope, or carry out a confirmed one.
pub async fn relocate(
    config: &SharedConfig,
    request: &records::moving::Request,
) -> Result<records::moving::Response, AppError> {
    post(config, Endpoint::RecordMove, request).await
}
