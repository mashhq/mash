//! Typed application facade shared by CLI and MCP.
use crate::AppError;
use crate::config::{self, ResolvedConfig};
use futures_util::{FutureExt, future::BoxFuture};
use std::path::{Path, PathBuf};

mod chats;
pub mod coverage;
pub mod doctor;
mod indexing;
pub mod insights;
mod inspection;
pub mod installation;
mod maintenance;
mod models;
mod operation;
pub mod output;
pub(crate) mod qdrant;
pub mod qdrant_prune;
mod query;
pub mod search;
pub mod setup;
mod traced;
pub mod uninstall;

pub use chats::DashboardCatalog;
#[cfg(any(test, feature = "test-support"))]
pub use chats::Response as ChatList;
pub(crate) use indexing::watch_targets;
pub use models::{
    BackfillSummary, ChatAttachment, IndexMode, IndexRequest, Operation, Paths, Reading, Request,
    Response, SearchMode, SearchResponse, StatusResponse, ViewResponse,
};
pub use setup::{InitPlan, InitReport, InitRequest, MARKETPLACE, join_plan};

pub fn execute(request: Request) -> BoxFuture<'static, Result<Response, AppError>> {
    execute_admitted(request, None).boxed()
}

pub fn execute_with_model_limit(
    request: Request,
    capacity: &tokio::sync::Semaphore,
) -> BoxFuture<'_, Result<Response, AppError>> {
    execute_admitted(request, Some(capacity)).boxed()
}

async fn execute_admitted(
    request: Request,
    capacity: Option<&tokio::sync::Semaphore>,
) -> Result<Response, AppError> {
    use tracing::Instrument;
    let operation = request.operation.name();
    async {
        let started = std::time::Instant::now();
        let observation = traced::begin(&request.operation, started);
        let deadline = request.operation.deadline();
        let run = within(deadline, execute_inner(request, capacity).boxed());
        let result = observation.run(run).await;
        tracing::Span::current().record("elapsed_ms", crate::progress::milliseconds(started));
        match &result {
            Ok(response) if response.needs_retry() => tracing::info!(outcome = "incomplete", "request completed"),
            Ok(_) => tracing::info!(outcome = "success", "request completed"),
            Err(error) => tracing::info!(outcome = "error", error_kind = ?error.error.kind, "request completed"),
        }
        result
    }
        .instrument(tracing::info_span!(
            "request",
            request_id = crate::observability::request_id(),
            process_id = std::process::id(),
            operation,
            elapsed_ms = tracing::field::Empty
        ))
        .await
}

async fn within<T>(
    deadline: Option<std::time::Duration>,
    work: impl std::future::Future<Output = Result<T, AppError>>,
) -> Result<T, AppError> {
    match deadline {
        Some(limit) => tokio::time::timeout(limit, work)
            .await
            .unwrap_or_else(|_| Err(AppError::search_timeout(limit))),
        None => work.await,
    }
}

async fn execute_inner(
    request: Request,
    capacity: Option<&tokio::sync::Semaphore>,
) -> Result<Response, AppError> {
    let Operation::Init(init) = &request.operation else {
        return execute_operation(request, capacity).await;
    };
    let index = init.index;
    let agent = init.backfill_memory;
    let paths = request.paths.clone();
    if let Some(agent) = agent {
        setup::backfill::supported(agent)?;
    }
    setup::preflight_with_join(&paths, init).await?;
    let mut response = setup::init(paths.clone(), init.clone()).await?;
    if index {
        // Setup is already applied, so a failed first index is reported with
        // it rather than replacing it.
        let first = Request {
            paths: paths.clone(),
            operation: setup::first_index(),
        };
        match execute_operation(first, capacity).await {
            Ok(indexed) => response.index = Some(Box::new(indexed)),
            Err(error) => {
                response.index_failed(error);
                return Ok(Response::Init(response));
            }
        }
    }
    if let Some(agent) = agent {
        response.memory = Some(setup::backfill::run(paths, agent).await?);
    }
    Ok(Response::Init(response))
}

async fn execute_operation(
    request: Request,
    capacity: Option<&tokio::sync::Semaphore>,
) -> Result<Response, AppError> {
    if let Operation::Installation { agents, probe } = &request.operation {
        return installation::inspect(agents.clone(), probe.clone(), request.paths.clone())
            .boxed()
            .await
            .map(Response::Installation);
    }
    // Uninstalling must work when the configuration no longer loads.
    if let Operation::Uninstall(uninstall) = &request.operation {
        return uninstall::run(request.paths.clone(), *uninstall)
            .boxed()
            .await
            .map(Response::Uninstall);
    }
    let path = request.paths.config;
    let configuration = crate::blocking(move || config::load(path.as_deref())).await?;
    let database = request.paths.db.unwrap_or_else(default_database_path);
    let models = request.paths.models_dir.unwrap_or_else(default_models_path);
    search::preflight(&configuration, &request.operation).await?;
    let uses_models = match &request.operation {
        Operation::Search { intent, .. } => {
            intent.unwrap_or(configuration.views.query.intent)
                == crate::views::exact::Intent::RelatedDiscussion
        }
        Operation::ModelsInstall => true,
        _ => false,
    };
    let model_permit = if uses_models {
        match capacity {
            Some(capacity) => Some(
                capacity
                    .acquire()
                    .await
                    .map_err(|_| AppError::internal("model worker unavailable"))?,
            ),
            None => None,
        }
    } else {
        None
    };
    let mut response = dispatch(request.operation, &configuration, &database, &models).await?;
    drop(model_permit);
    if let Response::Search(search) = &mut response {
        search.query = configuration.redaction.output().text(&search.query);
    }
    Ok(response)
}

#[cfg(any(test, feature = "test-support"))]
pub fn validate_search_request(request: &Request) -> Result<(), AppError> {
    let Operation::Search {
        shared_vector_search,
        query,
        intent,
        limit,
        offset,
        unit,
        fusion,
        ranking,
        filters,
        shared,
        local,
        ..
    } = &request.operation
    else {
        return Err(AppError::usage("expected a search request"));
    };
    // The node affects the resolved scope, but not syntax validation. Actual
    // execution resolves again with the current configuration and time cutoff.
    crate::views::config::Query::default().resolve(*limit, *offset, *unit)?;
    search::validate_vector(
        *shared_vector_search,
        intent.unwrap_or_default(),
        *local,
        true,
    )?;
    search::resolve_fusion(
        *fusion,
        intent.unwrap_or_default(),
        crate::views::config::Fusion::default(),
    )?;
    search::resolve_ranking(
        *ranking,
        intent.unwrap_or_default(),
        crate::views::config::Ranking::default(),
    )?;
    search::resolve(
        query,
        intent.unwrap_or_default(),
        filters.as_ref().clone(),
        *shared,
        *local,
        "local",
    )
    .map(|_| ())
}

pub fn validate_chat_request(
    input: &crate::chat_catalog::Request,
    local: bool,
    shared: bool,
) -> Result<(), AppError> {
    input.validate()?;
    if local && shared {
        return Err(AppError::usage(
            "local and shared thread discovery are mutually exclusive",
        ));
    }
    Ok(())
}

#[expect(
    clippy::too_many_lines,
    reason = "Keep the mechanical operation-to-core dispatch together."
)]
async fn dispatch(
    command: Operation,
    configuration: &ResolvedConfig,
    database: &Path,
    models: &Path,
) -> Result<Response, AppError> {
    match command {
        Operation::RecordCapture(request) => {
            crate::shared::client::records::capture(required_shared(configuration)?, &request)
                .await
                .map(Response::RecordCapture)
        }
        Operation::ExtractionCheckpoint(request) => {
            crate::shared::client::records::extraction(required_shared(configuration)?, &request)
                .await
                .map(Response::ExtractionCheckpoint)
        }
        Operation::ExtractRecords(request) => {
            crate::shared::client::records::extract(required_shared(configuration)?, &request)
                .await
                .map(Response::ExtractRecords)
        }
        Operation::RecordMatches(request) => {
            crate::shared::client::records::matches(required_shared(configuration)?, &request)
                .await
                .map(Response::RecordMatches)
        }
        Operation::RecallRecords(request) => {
            crate::shared::client::records::recall(required_shared(configuration)?, &request)
                .await
                .map(Response::RecallRecords)
        }
        Operation::RecordMutation(request) => {
            crate::shared::client::records::mutate(required_shared(configuration)?, &request)
                .await
                .map(Response::RecordMutation)
        }
        Operation::Records(request) => {
            let mut page =
                crate::shared::list_records(required_shared(configuration)?, &request).await?;
            for record in &mut page.records {
                record.redact(configuration.redaction.output());
            }
            Ok(Response::Records(page))
        }
        Operation::Record(request) => {
            let mut record =
                crate::shared::get_record(required_shared(configuration)?, &request).await?;
            record.redact(configuration.redaction.output());
            Ok(Response::Record(record))
        }
        query @ (Operation::Analytics(_)
        | Operation::AnalyticsSource { .. }
        | Operation::QuerySilver { .. }
        | Operation::QueryShared { .. }
        | Operation::QueryStructured { .. }) => {
            query::run(query, configuration, database, models).await
        }
        Operation::ExportSilver { directory } => {
            let database = database.to_path_buf();
            let source_node = configuration
                .shared
                .as_ref()
                .map(|shared| shared.node_id.clone());
            crate::blocking(move || crate::export::write(&database, &directory, source_node))
                .await
                .map(Response::ExportSilver)
        }
        Operation::ImportSilver {
            directory,
            database,
            keep_identity,
        } => crate::blocking(move || crate::export::load(&directory, &database, keep_identity))
            .await
            .map(Response::ImportSilver),
        Operation::ListAttachments { message_id, shared } => {
            inspection::list_attachments(configuration, message_id, shared)
                .await
                .map(Response::ListAttachments)
        }
        Operation::GetAttachment {
            message_id,
            attachment_id,
            shared,
        } => inspection::get_attachment(configuration, message_id, attachment_id, shared)
            .await
            .map(Response::GetAttachment),
        Operation::ChatAttachment(read) => inspection::chat_attachment(configuration, read)
            .await
            .map(Response::GetAttachment),
        Operation::DashboardCatalog => chats::dashboard(configuration)
            .await
            .map(Response::DashboardCatalog),
        Operation::ListChats { input, diagnostics } => {
            chats::run(configuration, *input, diagnostics)
                .await
                .map(Response::ListChats)
        }
        Operation::Index(request) => indexing::run(configuration, database, models, request)
            .await
            .map(Response::Index),
        Operation::Search {
            query,
            shared_vector_search,
            intent,
            limit,
            offset,
            unit,
            fusion,
            ranking,
            diagnostics,
            filters,
            shared,
            local,
        } => search::run(
            configuration,
            database,
            models,
            search::Input {
                shared_vector_search,
                query,
                intent,
                limit,
                offset,
                unit,
                fusion,
                ranking,
                diagnostics: diagnostics || traced::keeps_diagnostics(),
                filters: *filters,
                shared,
                local,
            },
        )
        .await
        .map(Response::Search),
        Operation::LiveSearch {
            query,
            limit,
            filters,
        } => search::live(configuration, database, query, limit, *filters)
            .await
            .map(Response::Search),
        Operation::ChatContext { id, context, node } | Operation::View { id, context, node } => {
            inspection::view(configuration, id, context, node)
                .await
                .map(Response::View)
        }
        Operation::ChatMessages {
            chat_id,
            offset,
            limit,
            node,
        } => inspection::chat_messages(configuration, chat_id, offset, limit, node)
            .await
            .map(Response::View),
        Operation::Status { coverage } => inspection::status(configuration, coverage)
            .await
            .map(|status| Response::Status(Box::new(status))),
        Operation::Doctor => Ok(Response::Doctor(
            doctor::examine(configuration, models).await,
        )),
        Operation::Installation { agents, probe } => installation::inspect(
            agents,
            probe,
            Paths {
                db: Some(database.to_path_buf()),
                config: Some(configuration.path.clone()),
                models_dir: Some(models.to_path_buf()),
            },
        )
        .await
        .map(Response::Installation),
        Operation::Forget { id } => maintenance::forget(database, models, configuration, id)
            .await
            .map(Response::Forget),
        Operation::ModelsInstall => maintenance::install_models(models, configuration)
            .await
            .map(Response::ModelsInstall),
        Operation::QdrantInstall => {
            let host = qdrant::Host::system()?;
            let installed = qdrant::install(&host, &configuration.qdrant, configuration.loaded);
            installed.await.map(Response::QdrantInstall)
        }
        Operation::QdrantUninstall { delete_storage } => {
            let host = qdrant::Host::system()?;
            let removed = qdrant::uninstall(&host, delete_storage).await;
            removed.map(Response::QdrantUninstall)
        }
        Operation::QdrantPrune(r) => qdrant_prune::respond(r, database, configuration).await,
        Operation::Init(_) => Err(AppError::internal("init runs before configuration loads")),
        Operation::Uninstall(_) => Err(AppError::internal(
            "uninstall runs before configuration loads",
        )),
    }
}

fn required_shared(configuration: &ResolvedConfig) -> Result<&config::SharedConfig, AppError> {
    configuration
        .shared
        .as_ref()
        .ok_or_else(|| AppError::configuration("configure a Mash service in `[server]` with `group_id`, `node_id`, `api_url` and `token_env`"))
}

/// Both mode publishes exactly the local index.
pub(crate) fn publication_config(configuration: &ResolvedConfig) -> Option<&config::SharedConfig> {
    (configuration.destination == config::IndexDestination::Both)
        .then_some(configuration.shared.as_ref())
        .flatten()
}

pub fn default_database_path() -> PathBuf {
    crate::platform::mash_home().map_or_else(
        || PathBuf::from("mash.sqlite3"),
        |directory| directory.join("mash.sqlite3"),
    )
}

pub fn default_models_path() -> PathBuf {
    crate::platform::mash_home().map_or_else(
        || PathBuf::from("models"),
        |directory| directory.join("models"),
    )
}

#[cfg(test)]
mod deadline_tests {
    use super::within;

    #[tokio::test]
    async fn a_stalled_search_returns_a_retryable_timeout() {
        let limit = std::time::Duration::from_millis(20);
        let stalled = std::future::pending::<Result<(), crate::AppError>>();
        let error = within(Some(limit), stalled).await.unwrap_err();
        assert_eq!(error.error.kind, crate::ErrorKind::SearchTimeout);
        assert!(error.error.retryable);
        // Work that finishes in time, or has no deadline, is untouched.
        assert!(within(Some(limit), async { Ok(()) }).await.is_ok());
        assert!(within(None, async { Ok(()) }).await.is_ok());
    }
}
