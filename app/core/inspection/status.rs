//! Read-only service readiness and client delivery state.
use super::super::models::StatusResponse;
use crate::AppError;
use crate::config::{ConnectionState, ResolvedConfig, ServerConnection};

pub(in crate::core) async fn status(
    configuration: &ResolvedConfig,
    coverage: Option<crate::core::coverage::Scope>,
    project: Option<&std::path::Path>,
) -> Result<StatusResponse, AppError> {
    if let Some(scope) = &coverage {
        scope.validate()?;
    }
    let (server, history) = server_status(configuration).await;
    let ready = history.as_ref().is_some_and(|history| {
        !history.nodes.is_empty() && history.nodes.iter().all(|node| node.lexical_current)
    });
    let queue = configuration
        .path
        .parent()
        .ok_or_else(|| AppError::configuration("configuration path has no parent directory"))?
        .join("ingestion");
    let (connectors, exporters, uploads) = crate::blocking({
        let mut configuration = configuration.clone();
        move || {
            crate::core::connector_control::load_packages(&mut configuration)?;
            Ok((
                super::connectors::inspect(&configuration, &queue),
                mash_protocol::delivery::inbox::inspect(&queue),
                mash_protocol::delivery::inspect(&queue),
            ))
        }
    })
    .await?;
    let (exporters, exporter_error) = match exporters {
        Ok(reports) => (reports, None),
        Err(error) => (Vec::new(), Some(error.error.message)),
    };
    let (uploads, upload_error) = match uploads {
        Ok(status) => (status, None),
        Err(error) => (None, Some(error.error.message)),
    };
    let coverage = match coverage {
        Some(scope) => Some(crate::core::coverage::server(configuration, scope).await?),
        None => None,
    };
    let rereads = history.as_ref().map_or_else(Vec::new, |history| {
        super::reread::advice(
            configuration
                .shared
                .as_ref()
                .map(|shared| shared.node_id.as_str()),
            configuration.since_days.is_some(),
            history,
            uploads.as_ref(),
        )
    });
    // Memory is read only from a service that answered, for a named project.
    let (memory, memory_error) = match (&configuration.shared, project) {
        (Some(server), Some(project)) if history.is_some() => {
            super::memory::memory(server, project).await
        }
        _ => (None, None),
    };
    // Background annotation, from a service that answered, when it is on.
    let background_annotation = match &configuration.shared {
        Some(server) if history.is_some() => super::background::background(server).await,
        _ => None,
    };
    Ok(StatusResponse {
        background_annotation,
        connectors,
        exporters,
        exporter_error,
        rereads,
        memory,
        memory_error,
        installation: crate::core::installation::summary(&configuration.connected_agents),
        ready,
        server,
        history,
        uploads,
        upload_error,
        coverage,
        watcher: crate::watch::service(&configuration.path),
        configuration: configuration.status(),
    })
}

async fn server_status(
    configuration: &ResolvedConfig,
) -> (Option<ServerConnection>, Option<crate::shared::Freshness>) {
    let mut server = configuration.shared.as_ref().map(ServerConnection::from);
    let history = if let (Some(config), Some(server)) = (&configuration.shared, &mut server) {
        let answer = crate::shared::freshness(config).await;
        server.service = crate::shared::client::window::answered(&config.api_url, &answer);
        match answer {
            Ok(history) => {
                server.state = ConnectionState::Ready;
                Some(history)
            }
            Err(error) => {
                server.state = ConnectionState::Unavailable;
                // A service without containers on this computer records
                // which of its programs keeps exiting.
                let said = crate::core::host().ok().and_then(|host| {
                    crate::core::host::local_connection(&host)
                        .is_some_and(|local| local.api_url == config.api_url)
                        .then(|| crate::core::host::diagnosis(&host))?
                });
                server.message = Some(match said {
                    Some(said) => format!("{} {said}", error.error.message),
                    None => error.error.message,
                });
                None
            }
        }
    } else {
        None
    };
    (server, history)
}
