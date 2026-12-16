//! Native discovery and durable delivery to the canonical service.
use super::models::IndexResponse;
use super::{IndexRequest, Operation, Request, required_shared};
use crate::{
    AppError,
    config::{self, ResolvedConfig},
    ingest as history,
    provider::Provider,
};

#[tracing::instrument(name = "index", skip_all)]
pub(super) async fn run(
    configuration: &ResolvedConfig,
    request: IndexRequest,
) -> Result<IndexResponse, AppError> {
    let options = resolve_index_options(
        configuration,
        &request.provider,
        request.since_days,
        request.all_history,
    )?;
    let reread = request.full || request.reading == super::Reading::Everything;
    deliver(configuration, options, reread).await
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
    let providers = configuration.providers.clone();
    let (found, sessions) = crate::blocking(move || {
        let found = session_roots(&providers, &sessions);
        Ok((found, sessions))
    })
    .await?;
    if found.is_empty() {
        return run(configuration, IndexRequest::default()).await;
    }
    let options = history::IndexOptions {
        providers: found,
        roots_are_authoritative: false,
        since_days: None,
        reach: history::discovery::Reach::Sessions(sessions),
    };
    deliver(configuration, options, false).await
}

/// Each configured agent's files that hold one of `sessions`. An agent whose
/// histories cannot be read here is left out; a whole pass reports why.
fn session_roots(
    providers: &crate::provider::ProviderRoots,
    sessions: &std::collections::BTreeSet<String>,
) -> crate::provider::ProviderRoots {
    let mut found = crate::provider::ProviderRoots::new();
    for (&provider, roots) in providers {
        let mut paths = Vec::new();
        for session in sessions {
            match history::discovery::session_paths(provider, roots, session) {
                Ok(held) => paths.extend(held),
                Err(error) => tracing::warn!(
                    provider = provider.as_str(),
                    error = %error.error.message,
                    "could not look for the cited session"
                ),
            }
        }
        paths.sort();
        paths.dedup();
        if !paths.is_empty() {
            found.insert(provider, paths);
        }
    }
    found
}

async fn deliver(
    configuration: &ResolvedConfig,
    options: history::IndexOptions,
    reread: bool,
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

pub(crate) fn watch_targets(request: &Request) -> Result<crate::watch::Targets, AppError> {
    let configuration = config::load(request.paths.config.as_deref())?;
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
    let mut roots = history::watch_roots(&options);
    roots.sort();
    roots.dedup();
    Ok(crate::watch::Targets {
        roots,
        files: vec![configuration.path],
    })
}

#[cfg(test)]
mod tests;
