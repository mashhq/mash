//! Shared builder transport and optional chart rendering for every caller.
use super::{Chart, ResultSet};
use crate::{
    AppError,
    analytics::{BuilderTiming, bound_result_rows, builder, encoded_size},
    config::ResolvedConfig,
    shared::client::analytics as client,
};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(rename = "AnalyticsBuilderQuery")]
pub struct Query {
    pub request: builder::Request,
    #[serde(default)]
    pub chart: Option<Chart>,
}

#[derive(Debug, Clone, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(rename = "AnalyticsBuilderResult")]
pub struct Response {
    pub version: u32,
    pub result: ResultSet,
    pub timing_ms: BuilderTiming,
    pub advice: Vec<builder::Advice>,
}

pub(super) async fn catalog(configuration: &ResolvedConfig) -> Result<builder::Catalog, AppError> {
    let result = client::builder_catalog(super::super::required_shared(configuration)?).await?;
    version(result.version)?;
    Ok(result)
}

pub(super) async fn inspect(
    configuration: &ResolvedConfig,
    input: &builder::Request,
) -> Result<builder::Inspection, AppError> {
    let result =
        client::builder_inspect(super::super::required_shared(configuration)?, input).await?;
    version(result.version)?;
    Ok(result)
}

pub(super) async fn run(
    configuration: &ResolvedConfig,
    input: Query,
) -> Result<Response, AppError> {
    if let Some(chart) = &input.chart {
        chart.validate()?;
    }
    let response = client::builder_query(
        super::super::required_shared(configuration)?,
        &input.request,
    )
    .await?;
    version(response.version)?;
    let maximum = input.request.limits.max_bytes as usize;
    let result = super::render_query(
        configuration,
        input.request.nodes,
        response.result,
        input.chart,
        input.request.limits,
    )
    .await?;
    let mut response = Response {
        version: response.version,
        result,
        timing_ms: response.timing_ms,
        advice: response.advice,
    };
    response.enforce_byte_limit(maximum)?;
    Ok(response)
}

impl Response {
    pub(super) fn enforce_byte_limit(&mut self, maximum: usize) -> Result<(), AppError> {
        if encoded_size(self)? <= maximum {
            return Ok(());
        }
        // Inline grammar duplicates rows. Preserve the chart descriptor so
        // callers can render the final bounded rows with the same chart API.
        self.result.vega = None;
        self.result.vega_lite = None;
        let size = encoded_size(self)?;
        bound_result_rows(
            &mut self.result.rows,
            &mut self.result.truncated,
            size,
            maximum,
        )
    }
}

fn version(value: u32) -> Result<(), AppError> {
    if value != 1 {
        return Err(AppError::usage(
            "Mash returned an unsupported analytical builder version",
        ));
    }
    Ok(())
}
