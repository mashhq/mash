//! Installed readers and their last locally observed scan.
use crate::config::ResolvedConfig;
use crate::provider::Provider;
use mash_protocol::connectors::{
    control::{ConnectorControl, Controls},
    manifest, report,
};
use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
};

#[derive(Debug, serde::Serialize, schemars::JsonSchema)]
pub struct ConnectorStatus {
    id: String,
    roots: Vec<PathBuf>,
    package_error: Option<String>,
    report: Option<report::Report>,
    report_error: Option<String>,
    control: Option<ConnectorControl>,
}

pub(super) fn inspect(configuration: &ResolvedConfig, queue: &Path) -> Vec<ConnectorStatus> {
    let shipped = manifest::bundled();
    let controls = Controls::load(queue);
    let mut readers = BTreeMap::new();
    if let Ok(shipped) = &shipped {
        for connector in shipped {
            readers.insert(connector.id.clone(), (Vec::new(), None));
        }
    }
    for (provider, roots) in &configuration.providers {
        if *provider != Provider::Custom {
            let id = provider.as_str();
            let error = match &shipped {
                Ok(shipped) => manifest::required(shipped, id)
                    .err()
                    .map(|error| error.error.message),
                Err(error) => Some(error.error.message.clone()),
            };
            readers.insert(id.to_owned(), (roots.clone(), error));
        }
    }
    for (id, connector) in &configuration.connectors {
        let error = manifest::configured(id, &connector.package)
            .err()
            .map(|error| error.error.message);
        readers.insert(id.clone(), (connector.roots.clone(), error));
    }
    readers
        .into_iter()
        .map(|(id, (roots, package_error))| {
            let (report, report_error) = match report::inspect(queue, &id) {
                Ok(report) => (report, None),
                Err(error) => (None, Some(error.error.message)),
            };
            ConnectorStatus {
                control: controls.as_ref().ok().map(|controls| controls.get(&id)),
                id,
                roots,
                package_error,
                report,
                report_error,
            }
        })
        .collect()
}
