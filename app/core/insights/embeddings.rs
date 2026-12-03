//! Installed local model inference for the analytical subprocess boundary.
use crate::{AppError, semantic::Models};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use std::path::Path;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Device {
    #[default]
    Auto,
    Cpu,
}

#[derive(Debug, Clone, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Text {
    pub fingerprint: String,
    pub content: String,
}

#[derive(Debug, Clone, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Input {
    pub texts: Vec<Text>,
    #[serde(default)]
    pub device: Device,
    #[serde(default)]
    pub accelerated: Option<bool>,
}

#[derive(Debug, Clone, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Vector {
    pub fingerprint: String,
    pub values: Vec<f64>,
}

#[derive(Debug, Clone, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Batch {
    pub vectors: Vec<Vector>,
    pub recipe: String,
    pub device: String,
    pub model: String,
    pub dimensions: usize,
}

impl Input {
    fn validate(&self) -> Result<(), AppError> {
        let bytes = self
            .texts
            .iter()
            .map(|text| text.content.len())
            .sum::<usize>();
        let mut fingerprints = std::collections::HashSet::new();
        if self.texts.is_empty()
            || self.texts.len() > 10_000
            || bytes > 8_000_000
            || self.texts.iter().any(|text| {
                text.content.trim().is_empty()
                    || text.fingerprint.is_empty()
                    || text.fingerprint.len() > 128
                    || !fingerprints.insert(&text.fingerprint)
            })
        {
            return Err(AppError::usage(
                "analytical embeddings require 1–10000 nonempty texts, unique fingerprints and at most 8 MB of text",
            ));
        }
        Ok(())
    }
}

pub async fn embed(models: &Path, accelerated: bool, input: Input) -> Result<Batch, AppError> {
    input.validate()?;
    let models = models.to_path_buf();
    crate::blocking(move || {
        let models = Models::new(models)
            .with_accelerated_embedding(input.accelerated.unwrap_or(accelerated));
        let tokenizer = models.analytical_tokenizer()?;
        let mut engine = match input.device {
            Device::Cpu => Engine::Cpu(Box::new(
                models
                    .load_search(crate::views::config::Ranking::Fusion)?
                    .ok_or_else(AppError::models_missing)?,
            )),
            Device::Auto => Engine::Automatic(
                models
                    .load_indexer()?
                    .ok_or_else(AppError::models_missing)?,
            ),
        };
        let mut vectors = Vec::with_capacity(input.texts.len());
        for text in &input.texts {
            let chunks = crate::semantic::analytical_chunks(&tokenizer, &text.content)?;
            let values = pooled(&mut engine, &chunks)?;
            vectors.push(Vector {
                fingerprint: text.fingerprint.clone(),
                values,
            });
        }
        Ok(Batch {
            vectors,
            recipe: format!(
                "{}:chars512-token254-weighted-mean-l2:v1",
                crate::semantic::SHARED_EMBEDDING_GENERATION
            ),
            device: engine.name().to_owned(),
            model: "all-MiniLM-L6-v2".to_owned(),
            dimensions: 384,
        })
    })
    .await
}

fn pooled(engine: &mut Engine, chunks: &[(&str, usize)]) -> Result<Vec<f64>, AppError> {
    let mut sum = vec![0.0; 384];
    for batch in chunks.chunks(32) {
        let texts = batch.iter().map(|(text, _)| *text).collect::<Vec<_>>();
        let vectors = engine.vectors(&texts)?;
        if vectors.len() != batch.len() {
            return Err(AppError::model(
                "unexpected analytical embedding vector count",
            ));
        }
        for ((_, tokens), values) in batch.iter().zip(vectors) {
            if values.len() != 384 || values.iter().any(|value| !value.is_finite()) {
                return Err(AppError::model("invalid analytical embedding vector"));
            }
            let norm = values.iter().map(|value| value * value).sum::<f64>().sqrt();
            if norm == 0.0 {
                return Err(AppError::model("zero analytical embedding vector"));
            }
            let weight = f64::from(
                u32::try_from(*tokens)
                    .map_err(|_| AppError::internal("invalid chunk token count"))?,
            );
            for (total, value) in sum.iter_mut().zip(values) {
                *total += value / norm * weight;
            }
        }
    }
    let norm = sum.iter().map(|value| value * value).sum::<f64>().sqrt();
    if norm == 0.0 {
        return Err(AppError::usage(
            "selected text contains no embeddable tokens",
        ));
    }
    for value in &mut sum {
        *value /= norm;
    }
    Ok(sum)
}

pub(super) async fn isolated(
    models: &Path,
    configuration: &crate::config::ResolvedConfig,
    mut input: Input,
    timeout_ms: u32,
) -> Result<Batch, AppError> {
    input.validate()?;
    let root = models.to_path_buf();
    crate::blocking(move || Models::new(root).require_installed()).await?;
    input.accelerated = Some(configuration.embeddings.accelerated());
    let executable = crate::platform::process::current_executable()?;
    let mut arguments = vec![
        "--models-dir".into(),
        models.as_os_str().to_owned(),
        "query".into(),
        "--analytics-embeddings".into(),
    ];
    if configuration.loaded {
        arguments.extend(["--config".into(), configuration.path.as_os_str().to_owned()]);
    }
    let input = serde_json::to_vec(&input)
        .map_err(|_| AppError::usage("invalid analytical embedding input"))?;
    let output = crate::platform::process::exchange(
        &executable,
        &arguments,
        input,
        std::time::Duration::from_millis(u64::from(timeout_ms)),
        64_000_000,
    )
    .await?;
    serde_json::from_slice(&output)
        .map_err(|_| AppError::usage("invalid analytical embedding response"))
}

enum Engine {
    Cpu(Box<crate::semantic::LoadedBackend>),
    Automatic(crate::semantic::LoadedIndexer),
}

impl Engine {
    fn vectors(&mut self, texts: &[&str]) -> Result<Vec<Vec<f64>>, AppError> {
        match self {
            Self::Cpu(backend) => crate::semantic::cpu_vectors(backend, texts),
            Self::Automatic(indexer) => indexer.shared_vectors(texts),
        }
    }

    fn name(&self) -> &'static str {
        match self {
            Self::Cpu(_) => "cpu",
            Self::Automatic(indexer) => indexer.engine(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn analytical_embeddings_bound_text_and_identity() {
        let text = Text {
            fingerprint: "source-a/unit".into(),
            content: "hello".into(),
        };
        let mut input = Input {
            texts: vec![text.clone()],
            device: Device::Cpu,
            accelerated: None,
        };
        assert!(input.validate().is_ok());
        input.texts.push(text);
        assert!(input.validate().is_err());
        input.texts.clear();
        assert!(input.validate().is_err());
    }
}
