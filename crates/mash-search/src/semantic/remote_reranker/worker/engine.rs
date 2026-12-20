//! Model selection, loading, and batching for the reranking worker.
use crate::AppError;
use std::path::{Path, PathBuf};

const BATCH: usize = 4;

pub struct Engine {
    root: PathBuf,
    /// Held only while the CPU does the scoring: with Core ML working it
    /// would be a second copy of the model in memory.
    cpu: Option<fastembed::TextRerank>,
    #[cfg(all(target_os = "macos", target_arch = "aarch64"))]
    accelerated: Option<crate::semantic::coreml::reranker::Pool>,
    #[cfg(windows)]
    accelerated: Option<(fastembed::TextRerank, &'static str)>,
    _assets_lease: Option<mash_model::file_lock::FileLock>,
}

impl Engine {
    pub fn load(root: &Path) -> Result<Self, AppError> {
        let (assets, assets_lease) = crate::semantic::models::leased_assets(root)?;
        #[cfg(all(target_os = "macos", target_arch = "aarch64"))]
        let accelerated = {
            let mut pool = crate::semantic::coreml::reranker::Pool::new(&assets, root);
            // Compile and load every input shape now. A search waits at most
            // its short time bound, and compiling a shape takes much longer.
            match pool.warm() {
                Ok(()) => Some(pool),
                Err(error) => {
                    tracing::warn!(reason = %error.error.message, "Core ML reranking is unavailable; this worker uses CPU");
                    None
                }
            }
        };
        // The same model the CPU runs, on the GPU. A machine without a
        // DirectX 12 card fails here, once.
        #[cfg(windows)]
        let accelerated = match crate::semantic::windows_gpu::load_accelerated_reranker(&assets) {
            Ok(model_and_engine) => Some(model_and_engine),
            Err(error) => {
                tracing::warn!(reason = %error.error.message, "Windows GPU reranking is unavailable; this worker uses CPU");
                None
            }
        };
        let mut engine = Self {
            root: assets,
            cpu: None,
            #[cfg(any(windows, all(target_os = "macos", target_arch = "aarch64")))]
            accelerated,
            _assets_lease: assets_lease,
        };
        if !engine.accelerated() {
            engine.cpu = Some(crate::semantic::models::load_reranker(&engine.root)?);
        }
        engine.scores("warm up", &["warm up"])?;
        Ok(engine)
    }

    /// Whether scores come from the GPU engine and not the CPU model.
    pub const fn accelerated(&self) -> bool {
        #[cfg(any(windows, all(target_os = "macos", target_arch = "aarch64")))]
        {
            self.accelerated.is_some()
        }
        #[cfg(not(any(windows, all(target_os = "macos", target_arch = "aarch64"))))]
        {
            false
        }
    }

    pub const fn name(&self) -> &'static str {
        #[cfg(windows)]
        if let Some((_, engine)) = &self.accelerated {
            return engine;
        }
        #[cfg(all(target_os = "macos", target_arch = "aarch64"))]
        if self.accelerated() {
            return "core-ml";
        }
        "cpu"
    }

    pub fn scores(&mut self, query: &str, documents: &[&str]) -> Result<Vec<f32>, AppError> {
        let mut order = (0..documents.len()).collect::<Vec<_>>();
        // Similar lengths share a batch, so short candidates are not padded to a long one.
        order.sort_by_key(|&index| documents[index].len());
        let mut scores = vec![f32::NEG_INFINITY; documents.len()];
        for indices in order.chunks(BATCH) {
            let batch = indices
                .iter()
                .map(|&index| documents[index])
                .collect::<Vec<_>>();
            for (&index, score) in indices.iter().zip(self.batch(query, &batch)?) {
                scores[index] = score;
            }
        }
        Ok(scores)
    }

    fn batch(&mut self, query: &str, documents: &[&str]) -> Result<Vec<f32>, AppError> {
        #[cfg(all(target_os = "macos", target_arch = "aarch64"))]
        if let Some(pool) = &mut self.accelerated {
            match pool.run(query, documents) {
                Ok(scores) => return Ok(scores),
                Err(error) => {
                    tracing::warn!(reason = %error.error.message, "Core ML reranking failed; this worker now uses CPU");
                    // Do not retry compilation or a failing device on every batch.
                    self.accelerated = None;
                }
            }
        }
        #[cfg(windows)]
        if let Some((model, engine)) = &mut self.accelerated {
            match model_scores(model, query, documents) {
                Ok(scores) => return Ok(scores),
                Err(error) => {
                    tracing::warn!(reason = %error.error.message, engine = *engine, "Windows GPU reranking failed; this worker now uses CPU");
                    // Do not retry a failing device on every batch.
                    self.accelerated = None;
                }
            }
        }
        let cpu = match &mut self.cpu {
            Some(cpu) => cpu,
            // The GPU engine has just failed; the CPU model was never loaded.
            empty => empty.insert(crate::semantic::models::load_reranker(&self.root)?),
        };
        model_scores(cpu, query, documents)
    }
}

/// One raw logit per document, in input order.
fn model_scores(
    model: &mut fastembed::TextRerank,
    query: &str,
    documents: &[&str],
) -> Result<Vec<f32>, AppError> {
    let results = model
        .rerank(query, documents, false, Some(BATCH))
        .map_err(|error| AppError::model(format!("reranking inference failed: {error}")))?;
    let mut scores = vec![None; documents.len()];
    for result in results {
        *scores
            .get_mut(result.index)
            .ok_or_else(|| AppError::model("reranker returned an invalid document index"))? =
            Some(result.score);
    }
    scores
        .into_iter()
        .collect::<Option<_>>()
        .ok_or_else(|| AppError::model("reranker returned too few scores"))
}
