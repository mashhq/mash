//! Native discovery and durable delivery to the canonical service.
use super::models::IndexResponse;
use super::{IndexRequest, Operation, Request, required_shared};
use crate::{
    AppError,
    config::{self, ResolvedConfig},
    ingest as history,
    provider::Provider,
};
use mash_protocol::connectors::{control::Controls, manifest, pool::Spec};

#[tracing::instrument(name = "index", skip_all)]
pub(super) async fn run(
    configuration: &ResolvedConfig,
    request: IndexRequest,
) -> Result<IndexResponse, AppError> {
    let configuration = with_packages(configuration).await?;
    let options = resolve_index_options(
        &configuration,
        &request.provider,
        request.since_days,
        request.all_history,
    )?;
    let reread = request.full || request.reading == super::Reading::Everything;
    deliver(
        &configuration,
        options,
        reread,
        reads_custom(&request.provider),
    )
    .await
}

/// Index only the histories that hold `sessions`, whatever their age, and of
/// a store shared by several sessions only those; every configured history
/// when none is found here, so a session whose files are named otherwise is
/// still published, by the whole pass. Its scans are not authoritative, so
/// they remove nothing they did not read, and the service counts them as
/// reading only what they chose.
#[tracing::instrument(name = "index_sessions", skip_all)]
pub(super) async fn sessions(
    configuration: &ResolvedConfig,
    sessions: std::collections::BTreeSet<String>,
) -> Result<IndexResponse, AppError> {
    let configuration = with_packages(configuration).await?;
    let options = history::IndexOptions {
        providers: configuration.providers.clone(),
        roots_are_authoritative: false,
        since_days: None,
        reach: history::discovery::Reach::Sessions(sessions),
    };
    let response = deliver(&configuration, options, false, true).await?;
    if response.summary.scanned_sources == 0 {
        return run(&configuration, IndexRequest::default()).await;
    }
    Ok(response)
}

async fn with_packages(configuration: &ResolvedConfig) -> Result<Box<ResolvedConfig>, AppError> {
    let mut configuration = Box::new(configuration.clone());
    crate::blocking(move || {
        super::connector_control::load_packages(&mut configuration)?;
        Ok(configuration)
    })
    .await
}

async fn deliver(
    configuration: &ResolvedConfig,
    options: history::IndexOptions,
    reread: bool,
    custom: bool,
) -> Result<IndexResponse, AppError> {
    let server = required_shared(configuration)?;
    let directory = configuration
        .path
        .parent()
        .ok_or_else(|| AppError::configuration("configuration path has no parent directory"))?
        .join("ingestion");
    let started = std::time::Instant::now();
    let _progress = crate::progress::Session;
    let summary = mash_protocol::delivery::scan::run(
        server,
        &directory,
        options,
        mash_protocol::delivery::scan::Policy {
            attachments: configuration.attachments.clone(),
            redaction: configuration.redaction.publication(),
            reread,
            parallel_reads: configuration.parallel_reads,
        },
        mash_protocol::delivery::scan::Packages {
            configured: Some(&configuration.connectors),
            include_custom: custom,
        },
    )
    .await?;
    let result = IndexResponse {
        summary,
        total_milliseconds: crate::progress::milliseconds(started),
    };
    crate::progress::emit(&crate::progress::Event {
        malformed_records: Some(result.summary.malformed_records),
        record_diagnostics: Some(result.summary.record_diagnostics.clone()),
        ..crate::progress::Event::new(
            if result.needs_retry() {
                crate::progress::Phase::Incomplete
            } else {
                crate::progress::Phase::Complete
            },
            result.total_milliseconds,
            (!result.needs_retry()).then_some(0),
        )
    });
    Ok(result)
}

fn resolve_index_options(
    configuration: &ResolvedConfig,
    requested_providers: &[Provider],
    since_days: Option<u32>,
    all_history: bool,
) -> Result<history::IndexOptions, AppError> {
    if since_days.is_some() && all_history {
        return Err(AppError::usage(
            "--since-days and --all-history cannot be used together",
        ));
    }
    if matches!(since_days, Some(days) if !(1..=36_500).contains(&days)) {
        return Err(AppError::usage("--since-days must be between 1 and 36500"));
    }

    let providers = if requested_providers.is_empty() {
        configuration.providers.clone()
    } else {
        requested_providers
            .iter()
            .filter(|&&provider| {
                provider != Provider::Custom
                    || configuration.providers.contains_key(&provider)
                    || !configuration
                        .connectors
                        .keys()
                        .any(|id| id.parse::<Provider>().is_err())
            })
            .map(|&provider| {
                configuration
                    .providers
                    .get(&provider)
                    .cloned()
                    .map(|roots| (provider, roots))
                    .ok_or_else(|| AppError::usage(format!("provider is not enabled: {provider}")))
            })
            .collect::<Result<_, _>>()?
    };

    // A range of its own narrower than the configured one reads too little
    // to show the agent's history is complete.
    let recent = !all_history
        && since_days.is_some_and(|days| {
            configuration
                .since_days
                .is_none_or(|configured| days < configured)
        });
    Ok(history::IndexOptions {
        providers,
        roots_are_authoritative: configuration.loaded,
        since_days: if all_history {
            None
        } else {
            since_days.or(configuration.since_days)
        },
        reach: if recent {
            history::discovery::Reach::Recent
        } else {
            history::discovery::Reach::Everything
        },
    })
}

fn reads_custom(requested: &[Provider]) -> bool {
    requested.is_empty() || requested.contains(&Provider::Custom)
}

pub(crate) fn watch_targets(
    request: &Request,
) -> Result<(crate::watch::Targets, Vec<Spec>), AppError> {
    let mut configuration = config::load(request.paths.config.as_deref())?;
    super::connector_control::load_packages(&mut configuration)?;
    let Operation::Index(IndexRequest {
        provider,
        since_days,
        all_history,
        ..
    }) = &request.operation
    else {
        return Err(AppError::usage("watch requires an index request"));
    };
    let options = resolve_index_options(&configuration, provider, *since_days, *all_history)?;
    let include_custom = reads_custom(provider);
    let ingestion = configuration.path.with_file_name("ingestion");
    let controls = Controls::load(&ingestion)?;
    let mut planned = Vec::new();
    let mut files = vec![configuration.path];
    let bundled = if options.providers.keys().any(|provider| {
        let id = provider.as_str();
        controls.get(id).enabled
            && (*provider == Provider::Custom || !configuration.connectors.contains_key(id))
    }) {
        manifest::bundled()
    } else {
        manifest::Catalog::default()
    };
    for (provider, configured_roots) in options.providers {
        let control = controls.get(provider.as_str());
        if !control.enabled {
            continue;
        }
        if provider == Provider::Custom {
            if let Ok(spec) = mash_protocol::delivery::scan::legacy_inbox_watch(
                &ingestion,
                configured_roots,
                mash_protocol::delivery::scan::Packages {
                    configured: Some(&configuration.connectors),
                    include_custom,
                },
                &bundled,
                options.roots_are_authoritative,
                control.generation,
            ) {
                planned.push(spec);
            }
        } else {
            let id = provider.as_str();
            let connector = if let Some(configured) = configuration.connectors.get(id) {
                let Ok(connector) = manifest::resolve(id, configured) else {
                    // Report the broken package in the index pass.
                    continue;
                };
                connector
            } else {
                let Ok(connector) = bundled.required(id) else {
                    // Report the missing or broken package in the index pass.
                    continue;
                };
                connector.clone()
            };
            files.extend(connector.watch_mount_points(&configured_roots));
            planned.push(Spec {
                connector,
                roots: configured_roots,
                authoritative: options.roots_are_authoritative,
                generation: control.generation,
            });
        }
    }
    if include_custom {
        for (id, configured) in &configuration.connectors {
            if id.parse::<Provider>().is_ok() {
                continue;
            }
            let control = controls.get(id);
            if !control.enabled {
                continue;
            }
            // The index pass reports invalid packages and still runs the
            // readers that could be loaded.
            if let Ok(connector) = manifest::resolve(id, configured) {
                files.extend(connector.watch_mount_points(&configured.roots));
                planned.push(Spec {
                    connector,
                    roots: configured.roots.clone(),
                    authoritative: false,
                    generation: control.generation,
                });
            }
        }
    }
    Ok((
        crate::watch::Targets {
            roots: Vec::new(),
            files,
        },
        planned,
    ))
}

#[cfg(test)]
mod tests;
