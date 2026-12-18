//! Service transport for one consented model operation.
use super::{Endpoint, SharedConfig, UPGRADE_INSIGHTS, decode, receive_with, request};
use crate::{
    AppError,
    insights::interpret::{Request, Response},
};

/// Interpretation has its own slots so model latency never queues SQL.
static INTERPRETATION: tokio::sync::Semaphore = tokio::sync::Semaphore::const_new(2);

/// One consented model request. The transport never replays it.
pub async fn interpret(config: &SharedConfig, input: &Request) -> Result<Response, AppError> {
    receive_with(
        request(config, reqwest::Method::POST, Endpoint::AnalyticsInterpret)?.json(input),
        2 * 1024 * 1024,
        &INTERPRETATION,
        Endpoint::AnalyticsInterpret.timeout(),
        decode_interpretation,
    )
    .await
    .map_err(|mut failure| {
        failure.error.retryable = false;
        failure
    })
}

fn decode_interpretation(bytes: &[u8], status: reqwest::StatusCode) -> Result<Response, AppError> {
    use crate::ErrorKind;
    if matches!(status.as_u16(), 400 | 429 | 503)
        && let Ok(error) = serde_json::from_slice::<AppError>(bytes)
        && matches!(
            error.error.kind,
            ErrorKind::Usage | ErrorKind::Configuration | ErrorKind::SourceChanged
        )
        && error.error.message.len() <= 4096
    {
        return Err(error);
    }
    if status == reqwest::StatusCode::NOT_FOUND {
        return Err(AppError::configuration(UPGRADE_INSIGHTS));
    }
    decode(bytes, status)
}
