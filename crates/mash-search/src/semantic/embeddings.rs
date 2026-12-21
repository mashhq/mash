//! Bounded model execution and vector conversion for the common gold engine.
#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
use super::coreml::CoreMlEmbeddingPool;
#[cfg(not(all(target_os = "macos", target_arch = "aarch64")))]
use super::models::load_local_embedding;
use super::retrieval::quantize_vector;
#[cfg(not(all(target_os = "macos", target_arch = "aarch64")))]
use super::{EMBEDDING_BATCH_SIZE, EMBEDDING_THREADS_PER_WORKER, EMBEDDING_WORKERS};
use crate::AppError;
#[cfg(not(all(target_os = "macos", target_arch = "aarch64")))]
use fastembed::TextEmbedding;
use std::path::Path;

#[cfg(not(all(target_os = "macos", target_arch = "aarch64")))]
pub(super) mod cpu;

pub struct EmbeddingPool {
    pub(super) backend: EmbeddingPoolBackend,
    pub(super) assets_lease: Option<mash_model::file_lock::FileLock>,
    /// Why the CPU is embedding although the GPU was asked for.
    pub(super) fallback: Option<String>,
}

pub(super) enum EmbeddingPoolBackend {
    #[cfg(any(test, feature = "test-support"))]
    Fixture(std::sync::Arc<super::test_embeddings::State>),
    #[cfg(not(all(target_os = "macos", target_arch = "aarch64")))]
    Cpu(Vec<TextEmbedding>),
    #[cfg(all(target_os = "macos", target_arch = "aarch64"))]
    CoreMl(Box<CoreMlEmbeddingPool>),
    #[cfg(windows)]
    WindowsGpu(Box<TextEmbedding>, &'static str),
}

#[derive(Debug, Eq, PartialEq)]
pub(super) struct EmbeddingGroup {
    pub(super) content: String,
    pub(super) message_ids: Vec<String>,
}

#[derive(Debug, Default, Eq, PartialEq)]
pub struct EmbeddingSummary {
    pub stored_vectors: u64,
    pub model_inferences: u64,
    pub reused_vectors: u64,
    /// The part of `model_inferences` a remote worker computed, and how long
    /// its requests took end to end, including any worker start.
    pub remote_inferences: u64,
    pub remote_milliseconds: u64,
    /// Where `[embeddings] accelerated` was asked for and the local model ran:
    /// the engine that ran it, and why that was the CPU when it was.
    pub accelerated_engine: Option<&'static str>,
    pub acceleration_fallback: Option<String>,
}

pub use crate::progress::EmbeddingProgress;

impl EmbeddingPool {
    /// Offline label experiment: retain document batches, isolate label inputs.
    #[cfg(test)]
    #[cfg_attr(
        all(target_os = "macos", target_arch = "aarch64"),
        allow(
            clippy::unused_self,
            reason = "the CPU-only experiment rejects Core ML backends"
        )
    )]
    pub fn singleton_label_vectors(&mut self, texts: &[&str]) -> Result<Vec<Vec<f64>>, AppError> {
        if texts.len() > 64 {
            return Err(AppError::usage("singleton label batch cap exceeded"));
        }
        #[cfg(not(all(target_os = "macos", target_arch = "aarch64")))]
        {
            let EmbeddingPoolBackend::Cpu(workers) = &mut self.backend else {
                return Err(AppError::usage("singleton labels require CPU inference"));
            };
            let groups = texts
                .iter()
                .map(|text| EmbeddingGroup {
                    content: (*text).to_owned(),
                    message_ids: Vec::new(),
                })
                .collect::<Vec<_>>();
            Ok(cpu::embed_singletons(workers, &groups)?
                .iter()
                .map(|vector| {
                    quantize_vector(vector)
                        .values
                        .into_iter()
                        .map(|value| f64::from(value.cast_signed()))
                        .collect()
                })
                .collect())
        }
        #[cfg(all(target_os = "macos", target_arch = "aarch64"))]
        Err(AppError::usage(
            "singleton label experiment requires the local CPU backend",
        ))
    }

    pub fn shared_vectors(&mut self, texts: &[&str]) -> Result<Vec<Vec<f64>>, AppError> {
        let groups = texts
            .iter()
            .map(|text| EmbeddingGroup {
                content: (*text).to_owned(),
                message_ids: Vec::new(),
            })
            .collect::<Vec<_>>();
        let vectors = self.embed_wave(&groups)?;
        if vectors.len() != texts.len() {
            return Err(AppError::model(
                "embedding model returned an unexpected result count",
            ));
        }
        Ok(vectors
            .iter()
            .map(|vector| {
                quantize_vector(vector)
                    .values
                    .into_iter()
                    .map(|value| f64::from(value.cast_signed()))
                    .collect()
            })
            .collect())
    }

    /// The engine embedding with this pool, as reports name it.
    pub const fn engine(&self) -> &'static str {
        match &self.backend {
            #[cfg(any(test, feature = "test-support"))]
            EmbeddingPoolBackend::Fixture(_) => "fixture",
            #[cfg(not(all(target_os = "macos", target_arch = "aarch64")))]
            EmbeddingPoolBackend::Cpu(_) => "cpu",
            #[cfg(all(target_os = "macos", target_arch = "aarch64"))]
            EmbeddingPoolBackend::CoreMl(_) => "core-ml",
            #[cfg(windows)]
            EmbeddingPoolBackend::WindowsGpu(_, engine) => engine,
        }
    }

    /// Why the CPU embeds although the GPU was asked for, when that is so.
    pub fn fallback(&self) -> Option<&str> {
        self.fallback.as_deref()
    }

    #[cfg(all(target_os = "macos", target_arch = "aarch64"))]
    pub(super) fn load_local(
        root: &Path,
        _watching: bool,
        _accelerated: bool,
    ) -> Result<Self, AppError> {
        Ok(Self {
            backend: EmbeddingPoolBackend::CoreMl(Box::new(CoreMlEmbeddingPool::load(root)?)),
            assets_lease: None,
            fallback: None,
        })
    }

    #[cfg(not(all(target_os = "macos", target_arch = "aarch64")))]
    pub(super) fn load_local(
        root: &Path,
        watching: bool,
        accelerated: bool,
    ) -> Result<Self, AppError> {
        // The GPU is chosen here, before any batch runs, and never mid-index.
        #[cfg(windows)]
        let fallback = if accelerated {
            match super::windows_gpu::load(root) {
                Ok((model, engine)) => {
                    return Ok(Self {
                        backend: EmbeddingPoolBackend::WindowsGpu(Box::new(model), engine),
                        assets_lease: None,
                        fallback: None,
                    });
                }
                Err(error) => Some(error.error.message),
            }
        } else {
            None
        };
        // The setting does nothing where Mash has no GPU engine of its own.
        #[cfg(not(windows))]
        let fallback = {
            let _ = accelerated;
            None
        };
        // Watchers favor a small persistent footprint over bulk throughput.
        // Keep the same waves and quantization batches regardless of concurrency.
        let worker_count = if watching { 1 } else { EMBEDDING_WORKERS };
        let workers = (0..worker_count)
            .map(|_| load_local_embedding(root, Some(EMBEDDING_THREADS_PER_WORKER)))
            .collect::<Result<Vec<_>, _>>()?;
        Ok(Self {
            backend: EmbeddingPoolBackend::Cpu(workers),
            assets_lease: None,
            fallback,
        })
    }

    #[tracing::instrument(name = "embedding_wave", skip_all, fields(inputs = groups.len()))]
    pub(super) fn embed_wave(
        &mut self,
        groups: &[EmbeddingGroup],
    ) -> Result<Vec<Vec<f32>>, AppError> {
        match &mut self.backend {
            #[cfg(any(test, feature = "test-support"))]
            EmbeddingPoolBackend::Fixture(state) => Ok(state.embed(groups.len())),
            #[cfg(not(all(target_os = "macos", target_arch = "aarch64")))]
            EmbeddingPoolBackend::Cpu(workers) => cpu::embed_wave(workers, groups),
            #[cfg(all(target_os = "macos", target_arch = "aarch64"))]
            EmbeddingPoolBackend::CoreMl(embedding) => embedding.embed(groups),
            #[cfg(windows)]
            EmbeddingPoolBackend::WindowsGpu(model, engine) => {
                super::windows_gpu::embed(model, groups, engine)
            }
        }
    }
}
