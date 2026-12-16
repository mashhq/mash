//! The service's graph routes: one node's neighbourhood, and nodes found by
//! their label.
use super::{Endpoint, post};
use crate::shared::protocol::graph::{Find, Found, Neighbourhood, Request};
use crate::{AppError, config::SharedConfig};

pub async fn neighbourhood(
    config: &SharedConfig,
    input: &Request,
) -> Result<Neighbourhood, AppError> {
    post(config, Endpoint::GraphNeighbourhood, input).await
}

pub async fn find(config: &SharedConfig, input: &Find) -> Result<Found, AppError> {
    post(config, Endpoint::GraphFind, input).await
}
