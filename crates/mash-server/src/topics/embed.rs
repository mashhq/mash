//! Embedding topic phrases and topic names with the model the service
//! builds search vectors with: its installed models when it has them, else
//! its configured remote worker. Nothing is downloaded; without either,
//! topics are not grouped and the service says why.
use super::build::Halt;
use mash_search::config::Embeddings;
use mash_search::semantic::{LoadedIndexer, Models};
use std::path::PathBuf;
use std::sync::Arc;

/// Texts embedded in one batch.
const BATCH: usize = 256;

/// Why topics cannot be grouped on this service.
pub(crate) const NO_MODEL: &str = "Grouping topics needs the search model on the Mash service: install it with `mash models install` and give the service its models directory (see Topics in the Insights guide).";

/// What the service embeds with.
#[derive(Clone)]
pub(crate) enum Embedder {
    Local {
        models: PathBuf,
        accelerated: bool,
        loaded: Arc<tokio::sync::Mutex<Option<LoadedIndexer>>>,
    },
    Remote(Embeddings),
}

impl Embedder {
    /// From the service's models directory and embedding configuration, or
    /// why it has none.
    pub(crate) fn of(
        models: Option<&std::path::Path>,
        execution: &Embeddings,
    ) -> Result<Self, String> {
        if let Some(models) = models
            && Models::new(models.to_path_buf()).is_installed()
        {
            return Ok(Self::Local {
                models: models.to_path_buf(),
                accelerated: execution.accelerated(),
                loaded: Arc::default(),
            });
        }
        match execution {
            Embeddings::Remote { .. } => Ok(Self::Remote(execution.clone())),
            Embeddings::Local { .. } => Err(NO_MODEL.to_owned()),
        }
    }

    /// The recipe kept with every vector: vectors of another are embedded
    /// again.
    pub(crate) fn recipe() -> String {
        format!(
            "{}:topic-phrase:v1",
            mash_search::semantic::SHARED_EMBEDDING_GENERATION
        )
    }

    /// Unit vectors for `texts`, in order.
    pub(crate) async fn embed(&self, texts: Vec<String>) -> Result<Vec<Vec<f32>>, Halt> {
        let mut vectors = Vec::with_capacity(texts.len());
        for batch in texts.chunks(BATCH) {
            #[cfg(all(test, feature = "test-support"))]
            super::maintenance::calibration::stage("embedding_batch_begin");
            let refs: Vec<&str> = batch.iter().map(String::as_str).collect();
            let embedded = match self {
                Self::Local {
                    models,
                    accelerated,
                    loaded,
                } => {
                    let mut pool = loaded.lock().await;
                    let mut build = mash_search::views::shared::Build::default();
                    let vectors = mash_search::views::shared::embed_texts(
                        models,
                        &mut pool,
                        &refs,
                        &mut build,
                        *accelerated,
                    )
                    .await
                    .map_err(|error| {
                        Halt(format!(
                            "Topic phrases could not be embedded: {}",
                            error.error.message
                        ))
                    })?;
                    #[cfg(all(test, feature = "test-support"))]
                    super::maintenance::calibration::embedding(
                        batch.len(),
                        build.model_load_milliseconds,
                        build.embedding_milliseconds,
                    );
                    vectors
                }
                Self::Remote(execution) => {
                    let client = mash_search::semantic::remote::Client::new(execution)
                        .map_err(|error| Halt(error.error.message))?;
                    client
                        .embed(&refs)
                        .await
                        .map_err(|error| {
                            Halt(format!(
                                "Topic phrases could not be embedded: {}",
                                error.error.message
                            ))
                        })?
                        .vectors
                }
            };
            if embedded.len() != batch.len() {
                return Err(Halt(
                    "the embedding model returned an unexpected number of vectors".into(),
                ));
            }
            for vector in embedded {
                #[expect(clippy::cast_possible_truncation, reason = "unit vector components")]
                let mut vector: Vec<f32> = vector.into_iter().map(|value| value as f32).collect();
                if !super::cluster::normalize(&mut vector) {
                    return Err(Halt("the embedding model returned an empty vector".into()));
                }
                vectors.push(vector);
            }
            #[cfg(all(test, feature = "test-support"))]
            super::maintenance::calibration::stage("embedding_batch_end");
        }
        Ok(vectors)
    }
}
