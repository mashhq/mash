//! Explicit placement of contextual reranking. Local reranking is the default
//! and the offline path; a remote worker is opt-in.
use crate::AppError;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize, schemars::JsonSchema)]
#[serde(tag = "backend", rename_all = "lowercase", deny_unknown_fields)]
pub enum Reranking {
    Local {
        /// Rerank through a managed GPU worker. Windows prefers Windows ML,
        /// then `DirectML`. Apple Silicon can opt in to experimental Core ML.
        /// Searches use the CPU while the worker is unavailable.
        #[serde(default = "accelerated_by_default")]
        #[cfg_attr(windows, serde(skip_serializing_if = "Clone::clone"))]
        #[cfg_attr(not(windows), serde(skip_serializing_if = "std::ops::Not::not"))]
        accelerated: bool,
    },
    Remote {
        url: String,
        token_env: String,
        /// How long a search waits for the worker before it reranks on the
        /// local CPU instead. A cold worker takes far longer than this.
        #[serde(default = "default_timeout")]
        timeout_milliseconds: u32,
    },
}

impl Default for Reranking {
    fn default() -> Self {
        Self::Local {
            accelerated: accelerated_by_default(),
        }
    }
}

const fn accelerated_by_default() -> bool {
    cfg!(windows)
}

const fn default_timeout() -> u32 {
    1500
}

/// A search should never wait much longer for a remote worker than the local
/// CPU reranker takes to answer it.
const TIMEOUT_MILLISECONDS: std::ops::RangeInclusive<u32> = 100..=10_000;

impl Reranking {
    pub fn validate(&self) -> Result<(), AppError> {
        let Self::Remote {
            url,
            token_env,
            timeout_milliseconds,
        } = self
        else {
            return Ok(());
        };
        super::embeddings::validate_service(url, token_env, "reranking")?;
        if !TIMEOUT_MILLISECONDS.contains(timeout_milliseconds) {
            return Err(AppError::configuration(
                "reranking timeout_milliseconds must be between 100 and 10000",
            ));
        }
        Ok(())
    }
}
