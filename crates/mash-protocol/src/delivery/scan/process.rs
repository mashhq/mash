//! Index history emitted by a shipped connector without reading its source in Mash.

use super::{Checkpoint, Queue, Scan, Summary, capture, command, identity, observe};
use crate::{
    AppError,
    config::{LegacyInbox, SharedConfig},
    connectors::{Discovery, Process, ScanError, manifest::Connector, pool::Lease, report},
    provider::Provider,
    shared::client::ingestion::drain,
};
use mash_ingest::{
    connector,
    discovery::Reach,
    ingestion::{Command, Observation},
};
use std::{collections::BTreeSet, path::PathBuf};

mod custom;
mod delivery;
mod read;
use delivery::{Delivered, Delivery, stamp};
#[cfg(all(test, unix))]
mod tests;

pub(super) struct PassConfig<'a> {
    pub roots: Vec<PathBuf>,
    pub authoritative: bool,
    pub reach: &'a Reach,
    pub provider: Provider,
    pub legacy_inbox: Option<&'a LegacyInbox>,
    pub scan: Scan,
}

pub(super) async fn run(
    config: &SharedConfig,
    queue: Queue,
    connector: &Connector,
    pass: PassConfig<'_>,
    summary: &mut Summary,
) -> Result<Queue, AppError> {
    let incomplete = summary.incomplete_scans;
    let failures = summary.connector_failures.len();
    let uploaded = summary.uploaded_sources;
    let queue = scan(config, queue, connector, pass, summary).await?;
    let state = match summary.connector_failures.get(failures) {
        Some(failure) => report::Scan::Failed {
            reason: failure.reason.chars().take(1024).collect(),
        },
        None if summary.incomplete_scans > incomplete => report::Scan::Incomplete,
        None => report::Scan::Complete,
    };
    let read = summary.uploaded_sources > uploaded;
    let id = connector.id.clone();
    crate::blocking(move || {
        if let Err(error) = report::record(&queue.directory, &id, state, read) {
            tracing::warn!(connector = %id, kind = ?error.error.kind, "could not save connector report");
        }
        Ok(queue)
    })
    .await
}

async fn scan(
    config: &SharedConfig,
    mut queue: Queue,
    connector: &Connector,
    pass: PassConfig<'_>,
    summary: &mut Summary,
) -> Result<Queue, AppError> {
    let PassConfig {
        roots,
        authoritative,
        reach,
        provider,
        legacy_inbox,
        scan,
    } = pass;
    let inbox = connector.is_legacy_inbox();
    let custom = (provider == Provider::Custom && !inbox).then_some(custom::Identity {
        exporter: &connector.id,
        legacy: legacy_inbox,
    });
    let sessions = match reach {
        Reach::Sessions(sessions) => Some(sessions.clone()),
        Reach::Everything | Reach::Recent => None,
    };
    let (mut lease, mut discovered) =
        match discover(connector, roots, authoritative, sessions.clone(), custom).await {
            Ok(opened) => opened,
            Err(error) => {
                summary.incomplete_scans += 1;
                summary.record_connector_failure(&connector.id, error);
                return Ok(queue);
            }
        };
    if sessions.is_some() && discovered.sources.is_empty() {
        if let Err(error) = lease.finish().await {
            summary.incomplete_scans += 1;
            summary.record_connector_failure(&connector.id, error);
        }
        return Ok(queue);
    }
    discovered
        .sources
        .sort_by_key(|source| std::cmp::Reverse(source.activity_ns));
    let initial_keys = keys(&discovered.sources);
    queue = command(
        queue,
        Command::StartScan {
            scan: scan.id.clone(),
            provider,
            authoritative,
            cutoff_modified_ns: scan.cutoff,
            selection: reach.selection(),
            interpretation_version: mash_ingest::certificate::interpretation_version(provider),
        },
    )
    .await?;
    queue = drain(config, queue).await?;
    let prune_inbox_reports = inbox && discovered.complete && sessions.is_none();
    let Delivered {
        queue,
        observed,
        mut complete,
        mut failure,
        inbox_reports,
    } = Delivery {
        config,
        scan: &scan,
        provider,
        custom,
    }
    .deliver(queue, &mut lease.process, discovered, summary)
    .await?;
    if authoritative && complete && failure.is_none() {
        match lease.process.scan(sessions).await {
            Ok(state) => complete = state.complete && keys(&state.sources) == initial_keys,
            Err(ScanError::Connector(error)) => failure = Some(error),
            Err(ScanError::Discovery(error)) => {
                complete = false;
                summary.record_connector_failure(&connector.id, error);
            }
        }
    }
    if let Some(error) = &failure {
        lease.failed(error);
    } else {
        failure = lease.finish().await.err();
    }
    let prune_inbox_reports = prune_inbox_reports && failure.is_none();
    if let Some(error) = failure {
        complete = false;
        summary.record_connector_failure(&connector.id, error);
    }
    summary.incomplete_scans += u64::from(!complete);
    let queue = finish(config, queue, scan.id, observed, complete).await?;
    inbox_reports.finish(queue, prune_inbox_reports).await
}

async fn discover(
    connector: &Connector,
    roots: Vec<PathBuf>,
    authoritative: bool,
    sessions: Option<BTreeSet<String>>,
    custom: Option<custom::Identity<'_>>,
) -> Result<(Lease, Discovery), AppError> {
    let mut lease = Lease::open(connector, roots, authoritative).await?;
    let discovered = match lease.process.scan(sessions).await {
        Ok(discovered) => discovered,
        Err(ScanError::Connector(error)) => {
            lease.failed(&error);
            return Err(error);
        }
        Err(ScanError::Discovery(error)) => {
            // A missing root can recover through this subscription.
            lease.retain_subscription();
            return Err(error);
        }
    };
    if discovered
        .sources
        .iter()
        .any(|source| !valid_identity(source, custom))
    {
        let error = AppError::usage("connector returned an invalid source identity");
        lease.failed(&error);
        return Err(error);
    }
    Ok((lease, discovered))
}

async fn finish(
    config: &SharedConfig,
    mut queue: Queue,
    scan_id: String,
    observed: Vec<Observation>,
    complete: bool,
) -> Result<Queue, AppError> {
    if !observed.is_empty() {
        queue = observe(queue, &scan_id, observed).await?;
    }
    queue = command(
        queue,
        Command::FinishScan {
            scan: scan_id,
            complete,
        },
    )
    .await?;
    drain(config, queue).await
}

fn keys(sources: &[connector::Source]) -> BTreeSet<String> {
    sources.iter().map(|source| source.key.clone()).collect()
}

fn valid_identity(source: &connector::Source, custom: Option<custom::Identity<'_>>) -> bool {
    if let Some(custom) = custom {
        !source.revision.is_empty()
            && (custom.legacy.is_none()
                || mash_ingest::inbox::format::identifier(&source.key).is_ok())
    } else {
        source.key.len() == 64 && source.key.bytes().all(|byte| byte.is_ascii_hexdigit())
    }
}
