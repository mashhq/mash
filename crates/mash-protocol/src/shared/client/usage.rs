//! Transport for an outbox whose destination the client has authorized.
use super::{Endpoint, get, post};
use crate::{
    AppError,
    config::SharedConfig,
    usage::{Fence, Receipt, Upload},
};

pub async fn fence(config: &SharedConfig) -> Result<Option<Fence>, AppError> {
    get(config, Endpoint::UsageFence).await
}

pub async fn upload(config: &SharedConfig, batch: &Upload) -> Result<Receipt, AppError> {
    batch.validate()?;
    post(config, Endpoint::UsageObservations, batch).await
}
