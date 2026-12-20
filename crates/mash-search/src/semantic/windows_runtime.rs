//! The ONNX Runtime environment shared by Windows GPU and CPU sessions.
use crate::AppError;
use ort::environment::Environment;
use std::sync::OnceLock;

#[cfg(all(target_arch = "x86_64", target_env = "msvc"))]
pub(super) mod catalog;

/// ONNX Runtime allows only one environment in a process. Let both the
/// accelerated loaders and the offline CPU fallback use that same handle.
pub(super) fn environment() -> Result<Environment, AppError> {
    static ENVIRONMENT: OnceLock<Result<Environment, String>> = OnceLock::new();
    ENVIRONMENT
        .get_or_init(|| {
            ort::init()
                .with_telemetry(false)
                .build()
                .map_err(|error| error.to_string())
        })
        .clone()
        .map_err(|error| AppError::model(format!("could not initialize ONNX Runtime: {error}")))
}
