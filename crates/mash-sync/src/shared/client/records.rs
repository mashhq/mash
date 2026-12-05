//! Typed memory operations against the canonical service.
use super::{Endpoint, post};
use crate::{AppError, config::SharedConfig, records};

pub async fn mutate(
    config: &SharedConfig,
    request: &records::Mutation,
) -> Result<records::Receipt, AppError> {
    post(config, Endpoint::RecordMutate, request).await
}

pub async fn capture(
    config: &SharedConfig,
    request: &records::capture::Request,
) -> Result<records::capture::Response, AppError> {
    post(config, Endpoint::RecordCapture, request).await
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
