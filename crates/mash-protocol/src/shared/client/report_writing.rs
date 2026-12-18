//! Authenticated report writing and read-only receipt polling.
use super::{Endpoint, post};
use crate::{
    AppError,
    config::SharedConfig,
    insights::{document_sections::WritingStatus, report_writing::Action},
};

pub async fn run(config: &SharedConfig, action: &Action) -> Result<WritingStatus, AppError> {
    post(config, Endpoint::ReportWriting, action).await
}
