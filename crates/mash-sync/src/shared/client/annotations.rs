//! The service's annotation routes: an estimate, a run started against it,
//! its progress and cancellation, one chat's annotation and the person's
//! correction of it, and the group's topics.
use super::{Endpoint, post};
use crate::shared::protocol::annotations::{
    Cancel, ChatAnnotation, ChatRequest, Correct, Corrected, Estimate, RunRequest, RunStatus,
    Selection, Start, background,
};
use crate::{AppError, config::SharedConfig};

pub async fn estimate(config: &SharedConfig, input: &Selection) -> Result<Estimate, AppError> {
    post(config, Endpoint::AnnotationEstimate, input).await
}

pub async fn start(config: &SharedConfig, input: &Start) -> Result<RunStatus, AppError> {
    post(config, Endpoint::AnnotationStart, input).await
}

pub async fn status(config: &SharedConfig) -> Result<RunStatus, AppError> {
    post(config, Endpoint::AnnotationStatus, &RunRequest::default()).await
}

pub async fn cancel(config: &SharedConfig, input: &Cancel) -> Result<RunStatus, AppError> {
    post(config, Endpoint::AnnotationCancel, input).await
}

pub async fn chat(config: &SharedConfig, input: &ChatRequest) -> Result<ChatAnnotation, AppError> {
    post(config, Endpoint::AnnotationChat, input).await
}

pub async fn correct(config: &SharedConfig, input: &Correct) -> Result<Corrected, AppError> {
    post(config, Endpoint::AnnotationCorrect, input).await
}

/// The group's topics, with how they stand.
pub async fn topics(
    config: &SharedConfig,
    input: &crate::shared::protocol::topics::Request,
) -> Result<crate::shared::protocol::topics::Topics, AppError> {
    post(config, Endpoint::Topics, input).await
}

/// Summarize one chat through both passes; long, so its own timeout.
pub async fn summarize(
    config: &SharedConfig,
    input: &ChatRequest,
) -> Result<crate::shared::protocol::chapters::ChatChapters, AppError> {
    post(config, Endpoint::AnnotationSummarize, input).await
}

/// Background annotation: its state, queue and spend.
pub async fn background(config: &SharedConfig) -> Result<background::Status, AppError> {
    post(
        config,
        Endpoint::AnnotationBackground,
        &background::Request::default(),
    )
    .await
}

/// What approving background annotation's version would mean.
pub async fn background_estimate(config: &SharedConfig) -> Result<background::Estimate, AppError> {
    post(
        config,
        Endpoint::AnnotationBackgroundEstimate,
        &background::Request::default(),
    )
    .await
}

/// A decision of the person's about background annotation.
pub async fn background_change(
    config: &SharedConfig,
    input: &background::Change,
) -> Result<background::Status, AppError> {
    post(config, Endpoint::AnnotationBackgroundChange, input).await
}
