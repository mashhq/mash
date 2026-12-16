//! Portable canonical history through the configured service.
use super::required_shared;
use crate::{AppError, config::ResolvedConfig, platform::durable, shared};
use shared::{client::archive as transport, protocol::archive};
use std::path::PathBuf;

#[derive(Debug, serde::Serialize, schemars::JsonSchema)]
pub struct Exported {
    pub directory: PathBuf,
    pub machine: String,
    pub manifest: archive::Manifest,
}

#[derive(Debug, serde::Serialize, schemars::JsonSchema)]
pub struct Imported {
    pub directory: PathBuf,
    pub machine: String,
    pub receipt: archive::Receipt,
    pub search_ready: bool,
}

pub(super) async fn export(
    configuration: &ResolvedConfig,
    directory: PathBuf,
) -> Result<Exported, AppError> {
    let server = required_shared(configuration)?;
    let path = directory.clone();
    let output =
        crate::blocking(move || durable::OutputDirectory::create(&path).map_err(AppError::io))
            .await?;
    let manifest = transport::download(server, &directory.join("history.jsonl")).await?;
    let encoded = serde_json::to_vec_pretty(&manifest)
        .map_err(|_| AppError::internal("could not encode archive manifest"))?;
    let path = directory.join("manifest.json");
    crate::blocking(move || {
        durable::replace(&path, &encoded).map_err(AppError::io)?;
        // The manifest is written after the verified, durable content file.
        drop(output.keep());
        Ok(())
    })
    .await?;
    Ok(Exported {
        directory,
        machine: server.node_id.clone(),
        manifest,
    })
}

pub(super) async fn import(
    configuration: &ResolvedConfig,
    directory: PathBuf,
) -> Result<Imported, AppError> {
    let server = required_shared(configuration)?;
    let path = directory.join("manifest.json");
    let manifest: archive::Manifest = crate::blocking(move || {
        let bytes = durable::read(&path, 64 * 1024).map_err(AppError::io)?;
        serde_json::from_slice(&bytes).map_err(|_| AppError::usage("invalid archive manifest"))
    })
    .await?;
    transport::validate_manifest(&manifest)?;
    let queue_directory = configuration
        .path
        .parent()
        .ok_or_else(|| AppError::configuration("configuration path has no parent directory"))?
        .join("ingestion");
    let target = mash_protocol::delivery::target(server);
    // Keep writer admission until the service returns its durable receipt.
    // Indexing cannot begin between the pristine check and the import commit.
    let _queue = crate::blocking(move || {
        let queue = mash_protocol::delivery::Queue::open(&queue_directory, &target)?;
        queue.require_pristine()?;
        Ok(queue)
    })
    .await?;
    let receipt = transport::upload(server, &directory.join("history.jsonl"), &manifest).await?;
    Ok(Imported {
        directory,
        machine: server.node_id.clone(),
        receipt,
        search_ready: true,
    })
}
