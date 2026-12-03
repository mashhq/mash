//! Explicit CPU inference retains the shared vector recipe on every platform.
use super::{LoadedBackend, retrieval::quantize_vector};
use crate::AppError;
mod chunks;
pub use chunks::chunks;

pub fn cpu_vectors(backend: &mut LoadedBackend, texts: &[&str]) -> Result<Vec<Vec<f64>>, AppError> {
    backend.embed(texts).map(|vectors| {
        vectors
            .iter()
            .map(|vector| {
                quantize_vector(vector)
                    .values
                    .into_iter()
                    .map(|value| f64::from(value.cast_signed()))
                    .collect()
            })
            .collect()
    })
}
