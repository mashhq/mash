//! Select readers and report package failures without interrupting other scans.
use super::{Packages, Summary};
use crate::{
    AppError,
    config::ConfiguredConnector,
    connectors::{
        control::Controls,
        manifest::{self, Catalog, Connector},
    },
    provider::Provider,
};
use mash_ingest::IndexOptions;
use std::{collections::BTreeSet, path::Path};

pub(super) async fn prepare_readers(
    directory: &Path,
    options: &mut IndexOptions,
    bundled: &Catalog,
    packages: Packages<'_>,
    #[cfg(test)] legacy_fixture: bool,
) -> Result<Controls, AppError> {
    let path = directory.to_owned();
    let controls = crate::blocking(move || Controls::load(&path)).await?;
    options
        .providers
        .retain(|provider, _| controls.get(provider.as_str()).enabled);
    #[cfg(test)]
    if legacy_fixture {
        return Ok(controls);
    }
    // Report missing packages before opening the queue when no reader can run.
    if !packages.custom().any(|(id, _)| controls.get(id).enabled) {
        let mut candidates = options.providers.keys().map(|provider| {
            let id = provider.as_str();
            if *provider == Provider::Custom || packages.get(id).is_some() {
                Ok(())
            } else {
                bundled.required(id).map(|_| ())
            }
        });
        if let Some(Err(error)) = candidates.next()
            && !candidates.any(|candidate| candidate.is_ok())
        {
            return Err(error);
        }
    }
    Ok(controls)
}

pub(super) async fn reader_for_scan(
    provider: Provider,
    packages: Packages<'_>,
    bundled: &Catalog,
    retired_inboxes: &BTreeSet<String>,
    summary: &mut Summary,
) -> Option<Connector> {
    let id = provider.as_str();
    if provider == Provider::Custom {
        return record_reader(id, bundled.inbox(retired_inboxes.clone()), summary);
    }
    if let Some(settings) = packages.get(id) {
        return load_for_scan(id, settings, summary).await;
    }
    record_reader(id, bundled.required(id).cloned(), summary)
}

pub(super) async fn load_for_scan(
    id: &str,
    settings: &ConfiguredConnector,
    summary: &mut Summary,
) -> Option<Connector> {
    let settings = settings.clone();
    let requested = id.to_owned();
    let reader = crate::blocking(move || manifest::resolve(&requested, &settings)).await;
    record_reader(id, reader, summary)
}

fn record_reader(
    id: &str,
    reader: Result<Connector, AppError>,
    summary: &mut Summary,
) -> Option<Connector> {
    match reader {
        Ok(connector) => Some(connector),
        Err(error) => {
            summary.incomplete_scans += 1;
            summary.record_connector_failure(id, error);
            None
        }
    }
}
