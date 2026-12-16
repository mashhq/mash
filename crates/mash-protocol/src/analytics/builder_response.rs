//! The answer to a query builder request, and the bounds every analytical
//! response is held to.
use super::{ResultSet, Scalar, builder};
use crate::AppError;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct BuilderTiming {
    /// Milliseconds waiting for the service's analytical admission semaphore.
    pub queue: f64,
    /// Milliseconds acquiring a database session, preparing, executing and
    /// decoding the bounded result, and completing the read-only transaction.
    pub database: f64,
    /// Server compilation and execution milliseconds, excluding HTTP transit
    /// and final response serialization.
    pub total: f64,
}

#[derive(Debug, Clone, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct BuilderResponse {
    pub version: u32,
    pub result: ResultSet,
    pub timing_ms: BuilderTiming,
    pub advice: Vec<builder::Advice>,
}

/// Encoded JSON plus the CLI's trailing newline counts toward the response cap.
pub fn encoded_size(value: &impl Serialize) -> Result<usize, AppError> {
    serde_json::to_vec(value)
        .map(|bytes| bytes.len() + 1)
        .map_err(|_| AppError::internal("analytical response could not be encoded"))
}

/// Remove trailing overflow rows without repeatedly encoding the
/// whole result. `size` must include the final envelope and all its metadata.
pub fn bound_result_rows(
    rows: &mut Vec<Vec<Scalar>>,
    truncated: &mut bool,
    mut size: usize,
    maximum: usize,
) -> Result<(), AppError> {
    while size > maximum {
        let Some(row) = rows.pop() else {
            return Err(AppError::usage(format!(
                "the result's columns and sources alone exceed its {maximum}-byte limit; select fewer columns or allow more bytes (up to 16000000)"
            )));
        };
        size -= encoded_size(&row)? - 1 + usize::from(!rows.is_empty());
        if !*truncated {
            size -= 1; // JSON true is one byte shorter than false.
            *truncated = true;
        }
    }
    Ok(())
}
