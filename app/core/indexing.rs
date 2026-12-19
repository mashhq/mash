//! Native discovery and durable delivery to the canonical service.
use super::models::IndexResponse;
use super::{IndexRequest, Operation, Request, required_shared};
use crate::{
    AppError,
    config::{self, ResolvedConfig},
    ingest as history,
    provider::Provider,
};
use mash_protocol::{
    connectors::pool::Spec,
    delivery::scan::{self, Packages},
};

#[tracing::instrument(name = "index", skip_all)]
pub(super) async fn run(
    configuration: &ResolvedConfig,
    request: IndexRequest,
) -> Result<IndexResponse, AppError> {
    let configuration = with_packages(configuration).await?;
    let options = requested_index_options(&configuration, &request)?;
    let reread = request.full || request.reading == super::Reading::Everything;
    deliver(
        &configuration,
        options,
        reread,
        packages_for(&configuration, &request),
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
    let packages = Packages {
        configured: Some(&configuration.connectors),
        include_custom: true,
        ..Packages::default()
    };
    let response = deliver(&configuration, options, false, packages).await?;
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
    packages: Packages<'_>,
) -> Result<IndexResponse, AppError> {
    let server = required_shared(configuration)?;
    let directory = configuration
        .path
        .parent()
        .ok_or_else(|| AppError::configuration("configuration path has no parent directory"))?
        .join("ingestion");
    let started = std::time::Instant::now();
    let _progress = crate::progress::Session;
    let summary = scan::run(
        server,
        &directory,
        options,
        scan::Policy {
            attachments: configuration.attachments.clone(),
            redaction: configuration.redaction.publication(),
            reread,
            parallel_reads: configuration.parallel_reads,
        },
        packages,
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
                        .values()
                        .any(|settings| !settings.roots.is_empty())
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

fn requested_index_options(
    configuration: &ResolvedConfig,
    request: &IndexRequest,
) -> Result<history::IndexOptions, AppError> {
    if !request.connector.is_empty() && !request.provider.is_empty() {
        return Err(AppError::usage(
            "select connectors or providers for an index pass",
        ));
    }
    let mut options = resolve_index_options(
        configuration,
        &request.provider,
        request.since_days,
        request.all_history,
    )?;
    if request.connector.is_empty() {
        return Ok(options);
    }
    for id in &request.connector {
        if !mash_model::provider::valid_exporter(id) {
            return Err(AppError::usage("invalid connector ID"));
        }
        let named = options
            .providers
            .keys()
            .any(|provider| provider.as_str() == id);
        let explicit = configuration
            .connectors
            .get(id)
            .is_some_and(|reader| !reader.roots.is_empty());
        if !named && !explicit {
            return Err(AppError::usage(format!(
                "connector has no configured history roots: {id}"
            )));
        }
    }
    options
        .providers
        .retain(|provider, _| request.connector.iter().any(|id| id == provider.as_str()));
    Ok(options)
}

fn packages_for<'a>(configuration: &'a ResolvedConfig, request: &'a IndexRequest) -> Packages<'a> {
    Packages {
        configured: Some(&configuration.connectors),
        include_custom: !request.connector.is_empty()
            || request.provider.is_empty()
            || request.provider.contains(&Provider::Custom),
        only: &request.connector,
    }
}

pub(crate) fn watch_targets(
    request: &Request,
) -> Result<(crate::watch::Targets, Vec<Spec>), AppError> {
    let mut configuration = config::load(request.paths.config.as_deref())?;
    super::connector_control::load_packages(&mut configuration)?;
    let Operation::Index(index) = &request.operation else {
        return Err(AppError::usage("watch requires an index request"));
    };
    let options = requested_index_options(&configuration, index)?;
    let ingestion = configuration.path.with_file_name("ingestion");
    let (mut files, planned) =
        scan::watch_plan(&ingestion, &options, packages_for(&configuration, index))?;
    files.push(configuration.path);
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
