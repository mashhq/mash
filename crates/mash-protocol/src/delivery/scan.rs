//! Deliver the history discovered by connector processes to the service.
use super::{Checkpoint, Queue, capture};
use crate::{
    AppError,
    config::{ConfiguredConnector, LegacyInbox, SharedConfig},
    connectors::manifest::{self, Connector},
    provider::Provider,
    shared::client::ingestion::drain,
};
use mash_ingest::{
    IndexOptions, discovery,
    ingestion::{Command, Observation},
};
use std::{
    collections::{BTreeMap, BTreeSet},
    path::Path,
    time::SystemTime,
};
#[cfg(test)]
mod legacy;
mod migration;
#[cfg(test)]
mod order;
mod process;
mod progress;
#[cfg(test)]
mod source;

#[derive(Debug, Default, serde::Serialize)]
pub struct Summary {
    pub scanned_sources: u64,
    pub uploaded_sources: u64,
    pub unchanged_sources: u64,
    pub rejected_sources: u64,
    pub incomplete_scans: u64,
    pub malformed_records: u64,
    pub record_diagnostics: mash_ingest::diagnostics::Diagnostics,
    pub history_revision: u64,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub connector_failures: Vec<ConnectorFailure>,
    #[serde(skip)]
    first_connector_error: Option<AppError>,
}

#[derive(Debug, serde::Serialize)]
pub struct ConnectorFailure {
    pub connector: String,
    pub reason: String,
}

impl Summary {
    fn record_connector_failure(&mut self, connector: &str, error: AppError) {
        let reason = error.error.message.clone();
        tracing::warn!(%connector, %reason, "connector scan interrupted");
        self.connector_failures.push(ConnectorFailure {
            connector: connector.to_owned(),
            reason,
        });
        if self.first_connector_error.is_none() {
            self.first_connector_error = Some(error);
        }
    }
}

#[derive(Clone)]
pub struct Policy {
    pub attachments: crate::attachments::Configuration,
    pub redaction: crate::redaction::Policy,
    pub reread: bool,
    /// Sources parsed at once (`[index] parallel_reads`), at least one.
    pub parallel_reads: usize,
}

struct Scan {
    id: String,
    cutoff: Option<i64>,
    recipe: String,
    policy: Policy,
    /// Whether the service takes observation batches and deltas.
    batched: bool,
}

#[derive(Clone, Copy, Default)]
pub struct Packages<'a> {
    pub configured: Option<&'a BTreeMap<String, ConfiguredConnector>>,
    pub include_custom: bool,
}

impl<'a> Packages<'a> {
    fn get(self, id: &str) -> Option<&'a ConfiguredConnector> {
        self.configured?.get(id)
    }

    fn custom(self) -> impl Iterator<Item = (&'a String, &'a ConfiguredConnector)> + Clone {
        self.configured
            .filter(|_| self.include_custom)
            .into_iter()
            .flatten()
            .filter(|(id, _)| id.parse::<Provider>().is_err())
    }
}

pub async fn run(
    config: &SharedConfig,
    directory: &Path,
    options: IndexOptions,
    policy: Policy,
    packages: Packages<'_>,
) -> Result<Summary, AppError> {
    let bundled =
        if options.providers.keys().any(|provider| {
            *provider != Provider::Custom && packages.get(provider.as_str()).is_none()
        }) {
            crate::blocking(manifest::bundled).await?
        } else {
            Vec::new()
        };
    run_scan(
        config,
        directory,
        options,
        policy,
        packages,
        &bundled,
        #[cfg(test)]
        false,
    )
    .await
}

async fn run_scan(
    config: &SharedConfig,
    directory: &Path,
    mut options: IndexOptions,
    policy: Policy,
    packages: Packages<'_>,
    bundled: &[Connector],
    #[cfg(test)] legacy_fixture: bool,
) -> Result<Summary, AppError> {
    let controls = prepare_readers(
        directory,
        &mut options,
        bundled,
        packages,
        #[cfg(test)]
        legacy_fixture,
    )
    .await?;
    let active = packages.custom().filter(|(id, _)| controls.get(id).enabled);
    let target = super::target(config);
    let directory = directory.to_owned();
    let mut queue = crate::blocking(move || Queue::open(&directory, &target)).await?;
    queue = drain(config, queue).await?;
    let pass_count = options.providers.len() + active.clone().count();
    let (isolated, migrated_inboxes) = prepare_custom(&queue.directory, packages).await?;
    let retired_inboxes: BTreeSet<_> = migrated_inboxes.keys().cloned().collect();
    // A delta left over from an interrupted pass is sent whole when this
    // pass reads its source: its checkpoint did not advance.
    queue.take_rejected_delta();
    let cutoff = discovery::cutoff_modified_ns(SystemTime::now(), options.since_days)?;
    let recipe = recipe(&policy)?;
    let mut summary = Summary::default();
    for (provider, roots) in options.providers {
        let authoritative =
            options.roots_are_authoritative && !(provider == Provider::Custom && isolated);
        let scan = new_scan(config, cutoff, &recipe, &policy)?;
        #[cfg(test)]
        if legacy_fixture {
            queue = Box::pin(legacy::run(
                config,
                queue,
                process::PassConfig {
                    roots,
                    authoritative,
                    reach: &options.reach,
                    provider,
                    legacy_inbox: None,
                    scan,
                },
                &retired_inboxes,
                &mut summary,
            ))
            .await?;
            continue;
        }
        let Some(connector) =
            reader_for_scan(provider, packages, bundled, &retired_inboxes, &mut summary).await?
        else {
            continue;
        };
        queue = Box::pin(process::run(
            config,
            queue,
            &connector,
            process::PassConfig {
                roots,
                authoritative,
                reach: &options.reach,
                provider,
                legacy_inbox: None,
                scan,
            },
            &mut summary,
        ))
        .await?;
    }
    for (id, connector) in active {
        let Some(installed) = load_for_scan(id, connector, &mut summary).await else {
            continue;
        };
        queue = Box::pin(process::run(
            config,
            queue,
            &installed,
            process::PassConfig {
                roots: connector.roots.clone(),
                // The service currently scopes authoritative scans by provider, so
                // a custom scan cannot prune other exporters' contributions.
                authoritative: false,
                reach: &options.reach,
                provider: Provider::Custom,
                legacy_inbox: migrated_inboxes.get(&installed.id),
                scan: new_scan(config, cutoff, &recipe, &policy)?,
            },
            &mut summary,
        ))
        .await?;
    }
    completed(queue, summary, pass_count).await
}

/// Use the same inbox worker and scan authority for subscriptions and indexing.
pub fn legacy_inbox_watch(
    directory: &Path,
    roots: Vec<std::path::PathBuf>,
    packages: Packages<'_>,
    authoritative: bool,
    generation: u32,
) -> Result<crate::connectors::pool::Spec, AppError> {
    let mut retired: BTreeSet<_> = migration::load_retired_inboxes(directory)?
        .into_keys()
        .collect();
    retired.extend(
        packages
            .custom()
            .filter_map(|(id, connector)| connector.legacy_inbox.as_ref().map(|_| id.clone())),
    );
    let isolated = !retired.is_empty()
        || packages.custom().next().is_some()
        || directory
            .join("custom-connectors")
            .try_exists()
            .map_err(AppError::io)?;
    Ok(crate::connectors::pool::Spec {
        connector: manifest::legacy_inbox(retired)?,
        roots,
        authoritative: authoritative && !isolated,
        generation,
    })
}

fn new_scan(
    config: &SharedConfig,
    cutoff: Option<i64>,
    recipe: &str,
    policy: &Policy,
) -> Result<Scan, AppError> {
    Ok(Scan {
        id: identity()?,
        cutoff,
        recipe: recipe.to_owned(),
        policy: policy.clone(),
        batched: speaks_protocol_2(config),
    })
}

async fn prepare_readers(
    directory: &Path,
    options: &mut IndexOptions,
    bundled: &[Connector],
    packages: Packages<'_>,
    #[cfg(test)] legacy_fixture: bool,
) -> Result<crate::connectors::control::Controls, AppError> {
    let path = directory.to_owned();
    let controls =
        crate::blocking(move || crate::connectors::control::Controls::load(&path)).await?;
    options
        .providers
        .retain(|provider, _| controls.get(provider.as_str()).enabled);
    for provider in options
        .providers
        .keys()
        .filter(|&&provider| provider != Provider::Custom)
    {
        #[cfg(test)]
        if legacy_fixture {
            continue;
        }
        if packages.get(provider.as_str()).is_none() {
            manifest::required(bundled, provider.as_str())?;
        }
    }
    Ok(controls)
}

async fn reader_for_scan(
    provider: Provider,
    packages: Packages<'_>,
    bundled: &[Connector],
    retired_inboxes: &BTreeSet<String>,
    summary: &mut Summary,
) -> Result<Option<Connector>, AppError> {
    if provider == Provider::Custom {
        let retired = retired_inboxes.clone();
        return match crate::blocking(move || manifest::legacy_inbox(retired)).await {
            Ok(reader) => Ok(Some(reader)),
            Err(error) => {
                summary.incomplete_scans += 1;
                summary.record_connector_failure(provider.as_str(), error);
                Ok(None)
            }
        };
    }
    let id = provider.as_str();
    if let Some(settings) = packages.get(id) {
        return Ok(load_for_scan(id, settings, summary).await);
    }
    manifest::required(bundled, id).map(|connector| Some(connector.clone()))
}

async fn load_for_scan(
    id: &str,
    settings: &ConfiguredConnector,
    summary: &mut Summary,
) -> Option<Connector> {
    let settings = settings.clone();
    let requested = id.to_owned();
    match crate::blocking(move || manifest::resolve(&requested, &settings)).await {
        Ok(connector) => Some(connector),
        Err(error) => {
            summary.incomplete_scans += 1;
            summary.record_connector_failure(id, error);
            None
        }
    }
}

async fn prepare_custom(
    directory: &Path,
    packages: Packages<'_>,
) -> Result<(bool, BTreeMap<String, LegacyInbox>), AppError> {
    let configured = packages.custom().next().is_some();
    let migrated = packages
        .custom()
        .filter_map(|(id, connector)| Some((id.clone(), connector.legacy_inbox.clone()?)))
        .collect();
    let directory = directory.to_owned();
    crate::blocking(move || {
        let isolated = custom_scans(&directory, configured)?;
        let retired = migration::retire_inboxes(&directory, migrated)?;
        Ok((isolated || !retired.is_empty(), retired))
    })
    .await
}

fn custom_scans(directory: &Path, configured: bool) -> Result<bool, AppError> {
    let marker = directory.join("custom-connectors");
    if marker.try_exists().map_err(AppError::io)? {
        return Ok(true);
    }
    if configured {
        // Record this before any pipe contribution can reach the service. An
        // inbox scan must not prune such contributions after a config edit.
        mash_model::platform::durable::replace(&marker, b"1\n").map_err(AppError::io)?;
    }
    Ok(configured)
}

/// Report only the revision acknowledged by the durable queue, then release it.
async fn completed(
    queue: Queue,
    mut summary: Summary,
    pass_count: usize,
) -> Result<Summary, AppError> {
    summary.history_revision = queue.delivery.history_revision;
    crate::blocking(move || {
        drop(queue);
        Ok(())
    })
    .await?;
    // Keep an explicit single-reader index failure as an error. When another
    // reader completed work, return its progress together with the failures.
    let first_error = summary.first_connector_error.take();
    if (pass_count == 1 || summary.scanned_sources == 0)
        && let Some(error) = first_error
    {
        return Err(error);
    }
    Ok(summary)
}

async fn command(mut queue: Queue, command: Command) -> Result<Queue, AppError> {
    crate::blocking(move || {
        queue.enqueue([Ok(command)], None)?;
        Ok(queue)
    })
    .await
}

/// Queue one batch of unchanged sources; the next drain sends it.
async fn observe(queue: Queue, scan: &str, sources: Vec<Observation>) -> Result<Queue, AppError> {
    let scan = scan.to_owned();
    command(queue, Command::ObserveSources { scan, sources }).await
}

/// Whether the service has said it speaks protocol 2, which takes
/// `ObserveSources` and source deltas. A service that has not said which
/// protocol it speaks is sent single observations and whole sources, which
/// every service takes.
fn speaks_protocol_2(config: &SharedConfig) -> bool {
    crate::shared::client::window::observed(&config.api_url)
        .is_some_and(|service| service.protocol >= OBSERVATION_BATCHES_AND_DELTAS)
}

/// The protocol that added `ObserveSources` and `BeginSource`'s `base`.
const OBSERVATION_BATCHES_AND_DELTAS: u32 = 2;

fn recipe(policy: &Policy) -> Result<String, AppError> {
    let input = serde_json::to_vec(&(policy.redaction.enabled(), &policy.attachments))
        .map_err(|_| AppError::internal("could not encode ingestion policy"))?;
    Ok(format!("{}:", blake3::hash(&input).to_hex()))
}

fn identity() -> Result<String, AppError> {
    let mut bytes = [0; 32];
    getrandom::fill(&mut bytes)
        .map_err(|_| AppError::internal("could not create upload identity"))?;
    Ok(blake3::hash(&bytes).to_hex().to_string())
}

#[cfg(test)]
mod tests;
