//! One-way deployment admission. A missing or changed receipt never opens it.
use axum::extract::Request;
use mash_model::{AppError, platform};
use mash_protocol::shared::server::deployment::{DeploymentGate, DeploymentPhase};
use std::path::{Path, PathBuf};
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};

#[derive(Clone, Default)]
pub(crate) struct Gate(Option<Arc<Pending>>);

struct Pending {
    path: PathBuf,
    receipt: DeploymentGate,
    active: AtomicBool,
}

impl Gate {
    pub(crate) async fn open(path: Option<&Path>, revision: &str) -> Result<Self, AppError> {
        let Some(path) = path else {
            return Ok(Self::default());
        };
        let receipt = read(path.to_owned()).await?;
        let hex = |value: &str, length| {
            value.len() == length
                && value
                    .bytes()
                    .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
        };
        if receipt.revision != revision
            || !hex(&receipt.revision, 40)
            || !hex(&receipt.operation, 32)
            || !hex(&receipt.probe_token, 64)
        {
            return Err(AppError::configuration(
                "invalid deployment admission receipt",
            ));
        }
        let active = AtomicBool::new(receipt.phase == DeploymentPhase::Active);
        Ok(Self(Some(Arc::new(Pending {
            path: path.to_owned(),
            receipt,
            active,
        }))))
    }

    pub(crate) async fn active(&self) -> bool {
        let Some(pending) = &self.0 else {
            return true;
        };
        if pending.active.load(Ordering::Acquire) {
            return true;
        }
        let Ok(current) = read(pending.path.clone()).await else {
            return false;
        };
        if current.revision != pending.receipt.revision
            || current.operation != pending.receipt.operation
            || current.probe_token != pending.receipt.probe_token
            || current.phase != DeploymentPhase::Active
        {
            return false;
        }
        // Activation is irreversible for this process, even if its controller
        // loses the reply. A rollback must consult the durable receipt too.
        pending.active.store(true, Ordering::Release);
        true
    }

    pub(crate) async fn wait(&self) {
        while !self.active().await {
            tokio::time::sleep(std::time::Duration::from_millis(250)).await;
        }
    }

    pub(crate) async fn admits(&self, request: &mut Request) -> bool {
        if self.active().await {
            return true;
        }
        self.proof(request).is_some()
    }

    pub(crate) fn proof(&self, request: &Request) -> Option<(String, String)> {
        let pending = self.0.as_ref()?;
        // This only permits the probe to reach the ordinary authorization
        // middleware. It still needs a valid machine token and group identity.
        if request.method() != axum::http::Method::GET || request.uri().path() != "/v1/freshness" {
            return None;
        }
        let mut tokens = request.headers().get_all("x-mash-deployment-probe").iter();
        let token = tokens.next()?;
        (tokens.next().is_none()
            && blake3::hash(token.as_bytes())
                == blake3::hash(pending.receipt.probe_token.as_bytes()))
        .then(|| {
            (
                pending.receipt.revision.clone(),
                pending.receipt.operation.clone(),
            )
        })
    }
}

async fn read(path: PathBuf) -> Result<DeploymentGate, AppError> {
    tokio::task::spawn_blocking(move || {
        let bytes = platform::durable::read(&path, 4096)
            .map_err(|_| AppError::configuration("could not read deployment admission receipt"))?;
        serde_json::from_slice(&bytes)
            .map_err(|_| AppError::configuration("invalid deployment admission receipt"))
    })
    .await
    .map_err(|_| AppError::internal("read deployment admission receipt"))?
}

#[cfg(test)]
mod tests;
