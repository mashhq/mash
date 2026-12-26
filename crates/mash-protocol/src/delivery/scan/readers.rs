//! Bind installed reader IDs to approved roots and canonical history scopes.
use super::{Packages, Summary};
use crate::{
    AppError,
    config::ConfiguredConnector,
    connectors::{
        control::{ConnectorControl, Controls},
        manifest::{self, Catalog, Connector},
        pool::Spec,
    },
    provider::Provider,
};
use mash_ingest::IndexOptions;
use std::path::{Path, PathBuf};

enum Source<'a> {
    Release,
    Configured(&'a ConfiguredConnector),
}

pub(super) struct Reader<'a> {
    pub(super) id: &'a str,
    pub(super) roots: &'a [PathBuf],
    pub(super) provider: Provider,
    source: Source<'a>,
    control: ConnectorControl,
}

impl Reader<'_> {
    pub(super) fn authoritative(&self, requested: bool) -> bool {
        // The service scopes deletion by canonical provider. An independent
        // connector cannot prune other exporters' contributions.
        requested && self.provider != Provider::Custom
    }

    fn resolve(&self, bundled: &Catalog) -> Result<Connector, AppError> {
        match self.source {
            Source::Release => bundled.required(self.id).cloned(),
            Source::Configured(settings) => manifest::resolve(self.id, settings),
        }
    }

    pub(super) async fn load_for_scan(
        &self,
        bundled: &Catalog,
        summary: &mut Summary,
    ) -> Option<Connector> {
        let reader = if let Source::Configured(settings) = self.source {
            let settings = settings.clone();
            let id = self.id.to_owned();
            crate::blocking(move || manifest::resolve(&id, &settings)).await
        } else {
            self.resolve(bundled)
        };
        match reader {
            Ok(connector) => Some(connector),
            Err(error) => {
                summary.incomplete_scans += 1;
                summary.record_connector_failure(self.id, error);
                None
            }
        }
    }
}

pub(super) fn plan_readers<'a>(
    options: &'a IndexOptions,
    packages: Packages<'a>,
    controls: &Controls,
) -> Vec<Reader<'a>> {
    let named = options.providers.iter().map(|(&provider, roots)| {
        let id = provider.as_str();
        let source = packages.get(id).map_or(Source::Release, Source::Configured);
        Reader {
            id,
            roots,
            provider,
            source,
            control: controls.get(id),
        }
    });
    let independent = packages.custom().map(|(id, settings)| Reader {
        id,
        roots: &settings.roots,
        provider: Provider::Custom,
        source: Source::Configured(settings),
        control: controls.get(id),
    });
    named
        .chain(independent)
        .filter(|reader| reader.control.enabled && packages.selects(reader.id))
        .collect()
}

pub(super) fn preflight(readers: &[Reader<'_>], bundled: &Catalog) -> Result<(), AppError> {
    // When every selected release reader is missing, report that before opening the queue.
    let mut candidates = readers.iter().map(|reader| match reader.source {
        Source::Release => bundled.required(reader.id).map(|_| ()),
        Source::Configured(_) => Ok(()),
    });
    if let Some(Err(error)) = candidates.next()
        && !candidates.any(|candidate| candidate.is_ok())
    {
        return Err(error);
    }
    Ok(())
}

pub fn watch_plan(
    directory: &Path,
    options: &IndexOptions,
    packages: Packages<'_>,
) -> Result<(Vec<PathBuf>, Vec<Spec>), AppError> {
    let controls = Controls::load(directory)?;
    let readers = plan_readers(options, packages, &controls);
    let bundled = if readers
        .iter()
        .any(|reader| !matches!(reader.source, Source::Configured(_)))
    {
        manifest::bundled()
    } else {
        Catalog::default()
    };
    let mut files = Vec::new();
    let mut specs = Vec::new();
    for reader in readers {
        // The index pass reports a broken package and still runs healthy peers.
        let Ok(connector) = reader.resolve(&bundled) else {
            continue;
        };
        files.extend(connector.watch_mount_points(reader.roots));
        specs.push(Spec {
            connector,
            roots: reader.roots.to_vec(),
            authoritative: reader.authoritative(options.roots_are_authoritative),
            generation: reader.control.generation,
        });
    }
    Ok((files, specs))
}
