//! Bind installed reader IDs to approved roots and canonical history scopes.
use super::{Packages, Summary, migration};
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
use std::{
    collections::BTreeSet,
    path::{Path, PathBuf},
};

enum Source<'a> {
    Release,
    Configured(&'a ConfiguredConnector),
    Inbox,
}

pub(super) struct Reader<'a> {
    pub(super) id: &'a str,
    pub(super) roots: &'a [PathBuf],
    pub(super) provider: Provider,
    source: Source<'a>,
    control: ConnectorControl,
}

impl Reader<'_> {
    pub(super) fn is_inbox(&self) -> bool {
        matches!(self.source, Source::Inbox)
    }

    pub(super) fn authoritative(&self, requested: bool, isolated_inbox: bool) -> bool {
        // The service scopes deletion by canonical provider. An independent
        // connector cannot prune other exporters' contributions.
        requested && (self.provider != Provider::Custom || self.is_inbox() && !isolated_inbox)
    }

    fn resolve(
        &self,
        bundled: &Catalog,
        retired: &BTreeSet<String>,
    ) -> Result<Connector, AppError> {
        match self.source {
            Source::Release => bundled.required(self.id).cloned(),
            Source::Configured(settings) => manifest::resolve(self.id, settings),
            Source::Inbox => bundled.inbox(retired.clone()),
        }
    }

    pub(super) async fn load_for_scan(
        &self,
        bundled: &Catalog,
        retired: &BTreeSet<String>,
        summary: &mut Summary,
    ) -> Option<Connector> {
        let reader = if let Source::Configured(settings) = self.source {
            let settings = settings.clone();
            let id = self.id.to_owned();
            crate::blocking(move || manifest::resolve(&id, &settings)).await
        } else {
            self.resolve(bundled, retired)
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
        let source = if provider == Provider::Custom {
            Source::Inbox
        } else {
            packages.get(id).map_or(Source::Release, Source::Configured)
        };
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
        Source::Configured(_) | Source::Inbox => Ok(()),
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
    let inbox = readers
        .iter()
        .any(Reader::is_inbox)
        .then(|| inbox_watch_state(directory, packages));
    let mut files = Vec::new();
    let mut specs = Vec::new();
    let no_retired = BTreeSet::new();
    for reader in readers {
        let (retired, isolated) = if reader.is_inbox() {
            let Some(Ok((retired, isolated))) = &inbox else {
                continue;
            };
            (retired, *isolated)
        } else {
            (&no_retired, false)
        };
        // The index pass reports a broken package and still runs healthy peers.
        let Ok(connector) = reader.resolve(&bundled, retired) else {
            continue;
        };
        files.extend(connector.watch_mount_points(reader.roots));
        specs.push(Spec {
            connector,
            roots: reader.roots.to_vec(),
            authoritative: reader.authoritative(options.roots_are_authoritative, isolated),
            generation: reader.control.generation,
        });
    }
    Ok((files, specs))
}

fn inbox_watch_state(
    directory: &Path,
    packages: Packages<'_>,
) -> Result<(BTreeSet<String>, bool), AppError> {
    let mut retired: BTreeSet<_> = migration::load_retired_inboxes(directory)?
        .into_keys()
        .collect();
    retired.extend(
        packages
            .migrating(true)
            .filter_map(|(id, connector)| connector.legacy_inbox.as_ref().map(|_| id.clone())),
    );
    let isolated = !retired.is_empty()
        || packages.migrating(true).next().is_some()
        || directory
            .join("custom-connectors")
            .try_exists()
            .map_err(AppError::io)?;
    Ok((retired, isolated))
}
