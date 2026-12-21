//! Native Windows GPU embedding and reranking through `FastEmbed`.
use super::embeddings::EmbeddingGroup;
use super::models::{read_model_file, read_tokenizer_files, snapshot};
use super::{
    EMBEDDING_MODEL, EMBEDDING_REPOSITORY, FP32_MODEL_FILE, RERANKER_MODEL, RERANKER_REPOSITORY,
};
use crate::AppError;
use fastembed::{
    InitOptionsUserDefined, QuantizationMode, RerankInitOptionsUserDefined, TextEmbedding,
    TextRerank, UserDefinedEmbeddingModel, UserDefinedRerankingModel,
};
use ort::ep;
use std::path::Path;

pub(super) fn load(root: &Path) -> Result<(TextEmbedding, &'static str), AppError> {
    #[cfg(all(target_arch = "x86_64", target_env = "msvc"))]
    if let Some(environment) = windows_ml() {
        let options = InitOptionsUserDefined::default()
            .with_environment(environment)
            .with_auto_device(fastembed::AutoDevicePolicy::PreferGPU);
        match embedding(root, options, "Windows ML") {
            Ok(model) => return Ok((model, "windows-ml")),
            Err(error) => {
                tracing::warn!(reason = %error.error.message, "Windows ML could not load embeddings; trying DirectML");
            }
        }
    }
    load_directml_embedding(root).map(|model| (model, "directml"))
}

pub(crate) fn load_accelerated_reranker(
    root: &Path,
) -> Result<(TextRerank, &'static str), AppError> {
    #[cfg(all(target_arch = "x86_64", target_env = "msvc"))]
    if let Some(environment) = windows_ml() {
        let options = RerankInitOptionsUserDefined::default()
            .with_environment(environment)
            .with_auto_device(fastembed::AutoDevicePolicy::PreferGPU);
        match reranker(root, options, "Windows ML") {
            Ok(model) => return Ok((model, "windows-ml")),
            Err(error) => {
                tracing::warn!(reason = %error.error.message, "Windows ML could not load reranking; trying DirectML");
            }
        }
    }
    load_reranker(root).map(|model| (model, "directml"))
}

#[cfg(all(target_arch = "x86_64", target_env = "msvc"))]
fn windows_ml() -> Option<ort::environment::Environment> {
    match super::windows_runtime::catalog::ready() {
        Ok(environment) => environment,
        Err(error) => {
            tracing::warn!(reason = %error.error.message, "Windows ML provider unavailable; trying DirectML");
            None
        }
    }
}

/// Load the model on the machine's GPU and run it once, so a machine without
/// a usable one is found out before indexing starts.
#[tracing::instrument(name = "load_directml_embedding", skip_all)]
fn load_directml_embedding(root: &Path) -> Result<TextEmbedding, AppError> {
    // ONNX Runtime skips software adapters, so this fails where there is no
    // DirectX 12 GPU, and it keeps small shape operations on the CPU.
    let provider = ep::DirectML::default().build().error_on_failure();
    let options = InitOptionsUserDefined::default()
        .with_environment(super::windows_runtime::environment()?)
        .with_execution_providers(vec![provider]);
    embedding(root, options, "DirectML")
}

fn embedding(
    root: &Path,
    options: InitOptionsUserDefined,
    engine: &str,
) -> Result<TextEmbedding, AppError> {
    let embedding_snapshot = snapshot(root, EMBEDDING_REPOSITORY)?;
    let file = embedding_snapshot.join(FP32_MODEL_FILE);
    if !file.is_file() {
        return Err(AppError::model(
            "the GPU embedding model is not installed; run `mash models install` again",
        ));
    }
    let info = TextEmbedding::get_model_info(&EMBEDDING_MODEL)
        .map_err(|error| AppError::model(format!("unknown embedding model: {error}")))?;
    let mut model = UserDefinedEmbeddingModel::new(
        read_model_file(&file)?,
        read_tokenizer_files(&embedding_snapshot)?,
    )
    .with_quantization(QuantizationMode::None);
    model.pooling = TextEmbedding::get_default_pooling_method(&EMBEDDING_MODEL);
    model.output_key.clone_from(&info.output_key);
    let mut embedding = TextEmbedding::try_new_from_user_defined(model, options)
        .map_err(|error| unavailable(engine, &error))?;
    embedding
        .embed(vec!["warm up"], None)
        .map_err(|error| AppError::model(format!("{engine} could not run the model: {error}")))?;
    Ok(embedding)
}

#[tracing::instrument(name = "windows_gpu_embedding_batch", skip_all, fields(inputs = groups.len(), engine = engine))]
pub(super) fn embed(
    model: &mut TextEmbedding,
    groups: &[EmbeddingGroup],
    engine: &str,
) -> Result<Vec<Vec<f32>>, AppError> {
    let texts = groups
        .iter()
        .map(|group| group.content.as_str())
        .collect::<Vec<_>>();
    // One wave is one device batch.
    model
        .embed(texts, Some(groups.len().max(1)))
        .map_err(|error| AppError::model(format!("{engine} embedding inference failed: {error}")))
}

/// The reranker the CPU runs, on the GPU, run once before it is offered.
#[tracing::instrument(name = "load_directml_reranker", skip_all)]
fn load_reranker(root: &Path) -> Result<TextRerank, AppError> {
    let provider = ep::DirectML::default().build().error_on_failure();
    let options = RerankInitOptionsUserDefined::default()
        .with_environment(super::windows_runtime::environment()?)
        .with_execution_providers(vec![provider]);
    reranker(root, options, "DirectML")
}

fn reranker(
    root: &Path,
    options: RerankInitOptionsUserDefined,
    engine: &str,
) -> Result<TextRerank, AppError> {
    let reranker_snapshot = snapshot(root, RERANKER_REPOSITORY)?;
    let info = TextRerank::get_model_info(&RERANKER_MODEL);
    let model = UserDefinedRerankingModel::new(
        reranker_snapshot.join(info.model_file),
        read_tokenizer_files(&reranker_snapshot)?,
    );
    let mut reranker = TextRerank::try_new_from_user_defined(model, options)
        .map_err(|error| unavailable(engine, &error))?;
    reranker
        .rerank("warm up", ["warm up"], false, None)
        .map_err(|error| AppError::model(format!("{engine} could not run the model: {error}")))?;
    Ok(reranker)
}

/// Why a model could not be loaded on the GPU, in words a result can show.
fn unavailable(engine: &str, error: &fastembed::Error) -> AppError {
    let detail = error.to_string();
    if engine == "DirectML" && detail.contains("No devices detected") {
        AppError::model("no DirectX 12 graphics card was found")
    } else {
        AppError::model(format!("{engine} could not load the model: {detail}"))
    }
}

#[cfg(all(test, target_arch = "x86_64", target_env = "msvc"))]
mod tests;
