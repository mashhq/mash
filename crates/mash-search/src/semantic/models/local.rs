//! The CPU embedding and reranking sessions, including Windows GPU fallback.
use super::{EMBEDDING_MODEL, EMBEDDING_REPOSITORY, RERANKER_MODEL};
use crate::AppError;
use crate::semantic::RERANKER_REPOSITORY;
use fastembed::{
    AutoDevicePolicy, InitOptionsUserDefined, RerankInitOptionsUserDefined, TextEmbedding,
    TextRerank, UserDefinedEmbeddingModel, UserDefinedRerankingModel,
};
use std::path::Path;

pub(in crate::semantic) fn load_reranker(root: &Path) -> Result<TextRerank, AppError> {
    let snapshot = super::snapshot(root, RERANKER_REPOSITORY)?;
    let info = TextRerank::get_model_info(&RERANKER_MODEL);
    let model = UserDefinedRerankingModel::new(
        snapshot.join(info.model_file),
        super::read_tokenizer_files(&snapshot)?,
    );
    let options =
        RerankInitOptionsUserDefined::default().with_auto_device(AutoDevicePolicy::PreferCPU);
    #[cfg(windows)]
    let options = options.with_environment(crate::semantic::windows_runtime::environment()?);
    TextRerank::try_new_from_user_defined(model, options)
        .map_err(|error| AppError::model(format!("failed to load reranking model: {error}")))
}

pub(in crate::semantic) fn load_local_embedding(
    root: &Path,
    intra_threads: Option<usize>,
) -> Result<TextEmbedding, AppError> {
    let snapshot = super::snapshot(root, EMBEDDING_REPOSITORY)?;
    let info = TextEmbedding::get_model_info(&EMBEDDING_MODEL)
        .map_err(|error| AppError::model(format!("unknown embedding model: {error}")))?;
    let mut model = UserDefinedEmbeddingModel::new(
        super::read_model_file(&snapshot.join(&info.model_file))?,
        super::read_tokenizer_files(&snapshot)?,
    )
    .with_quantization(TextEmbedding::get_quantization_mode(&EMBEDDING_MODEL));
    model.pooling = TextEmbedding::get_default_pooling_method(&EMBEDDING_MODEL);
    model.output_key.clone_from(&info.output_key);

    let options = InitOptionsUserDefined::default().with_auto_device(AutoDevicePolicy::PreferCPU);
    #[cfg(windows)]
    let options = options.with_environment(crate::semantic::windows_runtime::environment()?);
    let options = match intra_threads {
        Some(threads) => options.with_intra_threads(threads),
        None => options,
    };
    TextEmbedding::try_new_from_user_defined(model, options)
        .map_err(|error| AppError::model(format!("failed to load embedding model: {error}")))
}
