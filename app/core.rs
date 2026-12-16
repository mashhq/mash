//! Typed application facade shared by CLI and MCP.
use crate::AppError;
use crate::config::{self, ResolvedConfig};
use futures_util::{FutureExt, future::BoxFuture};
use std::path::{Path, PathBuf};

pub mod annotations;
pub mod archive;
pub mod assistant;
mod chats;
pub mod coverage;
pub mod doctor;
pub mod graph;
pub mod icons;
mod indexing;
pub mod insights;
mod inspection;
pub mod installation;
mod maintenance;
mod memory;
mod models;
mod operation;
pub mod output;
mod projects;
mod query;
pub mod questions;
pub mod search;
#[cfg(test)]
mod service_tests;
mod session_evidence;
#[cfg(feature = "test-support")]
pub use session_evidence::{Bound as SaveBound, mutate_within as save_within};
pub mod setup;
pub use mash_stack as stack;

/// The service on this computer, its Insights runtime checked with the
/// types Mash reads that runtime's answers with.
pub fn host() -> Result<stack::Host, AppError> {
    stack::Host::system(insights::ANSWERS)
}
mod traced;
pub mod uninstall;

pub use chats::DashboardCatalog;
#[cfg(any(test, feature = "test-support"))]
pub use chats::Response as ChatList;
pub(crate) use indexing::watch_targets;
pub use models::{
    ChatAttachment, IndexRequest, Operation, Paths, Reading, Request, Response, SearchMode,
    SearchResponse, StatusResponse, ViewResponse,
};
pub use setup::{
    InitPlan, InitReport, InitRequest, LocalService, MARKETPLACE, ServiceOutcome,
    ensure_local_service, join_plan,
};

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
    let service = setup::preflight_with_join(&paths, init).await?;
    let mut response = setup::init(paths.clone(), init.clone()).await?;
    response.service = service;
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
    // So must starting and stopping the service: an upgrade begins with the
    // first, before `init` has brought an earlier configuration up to date.
    match &request.operation {
        Operation::ServiceStart { runtime } => {
            return stack::start_with(&crate::core::host()?, *runtime)
                .boxed()
                .await
                .map(Response::ServiceStart);
        }
        Operation::InsightsInstall => {
            return stack::insights::install(&crate::core::host()?)
                .boxed()
                .await
                .map(Response::Insights);
        }
        Operation::InsightsUninstall => {
            return stack::insights::uninstall(&crate::core::host()?)
                .boxed()
                .await
                .map(Response::Insights);
        }
        Operation::ServiceStop => {
            return stack::stop(&crate::core::host()?)
                .boxed()
                .await
                .map(Response::ServiceStop);
        }
        _ => {}
    }
    let path = request.paths.config;
    let configuration = crate::blocking(move || config::load(path.as_deref())).await?;
    traced::context(&configuration);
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
    let mut response = dispatch(request.operation, &configuration, &models)
        .boxed()
        .await?;
    drop(model_permit);
    if let Response::Search(search) = &mut response {
        search.query = configuration.redaction.output().text(&search.query);
    }
    Ok(response)
}

#[cfg(any(test, feature = "test-support"))]
pub fn validate_search_request(request: &Request) -> Result<(), AppError> {
    let Operation::Search {
        query,
        intent,
        limit,
        offset,
        unit,
        fusion,
        ranking,
        filters,
        ..
    } = &request.operation
    else {
        return Err(AppError::usage("expected a search request"));
    };
    // The node affects the resolved scope, but not syntax validation. Actual
    // execution resolves again with the current configuration and time cutoff.
    crate::views::config::Query::default().resolve(*limit, *offset, *unit)?;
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
        "local",
    )
    .map(|_| ())
}

#[expect(
    clippy::too_many_lines,
    reason = "Keep the mechanical operation-to-core dispatch together."
)]
async fn dispatch(
    command: Operation,
    configuration: &ResolvedConfig,
    models: &Path,
) -> Result<Response, AppError> {
    match command {
        read @ (Operation::RecordCapture(_)
        | Operation::ExtractionCheckpoint(_)
        | Operation::RecordMatches(_)
        | Operation::RecallRecords(_)
        | Operation::RecordQueue(_)
        | Operation::Records(_)
        | Operation::Record(_)) => memory::read(read, configuration).await,
        project @ (Operation::Projects(_)
        | Operation::ProjectChange(_)
        | Operation::RecordMove(_)) => projects::run(project, configuration).await,
        Operation::ExtractRecords(request) => {
            crate::shared::client::records::extract(required_shared(configuration)?, &request)
                .await
                .map(Response::ExtractRecords)
        }
        Operation::RecordMutation(request) => maintenance::mutate_record(configuration, &request)
            .await
            .map(Response::RecordMutation),
        Operation::RecordReview(request) => {
            crate::shared::client::records::review(required_shared(configuration)?, &request)
                .await
                .map(Response::RecordMutation)
        }
        query @ (Operation::Analytics(_) | Operation::Query { .. }) => {
            query::run(query, configuration, models).await
        }
        Operation::ExportSilver { directory } => archive::export(configuration, directory)
            .await
            .map(Response::ExportSilver),
        Operation::ImportSilver { directory } => archive::import(configuration, directory)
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
        Operation::Index(request) => indexing::run(configuration, request)
            .await
            .map(Response::Index),
        Operation::Search {
            query,
            intent,
            limit,
            offset,
            unit,
            fusion,
            ranking,
            vector_search,
            diagnostics,
            filters,
        } => search::run(
            configuration,
            models,
            search::Input {
                query,
                intent,
                limit,
                offset,
                unit,
                fusion,
                ranking,
                vector_search,
                diagnostics: diagnostics || traced::keeps_diagnostics(),
                filters: *filters,
            },
        )
        .await
        .map(Response::Search),
        Operation::LiveSearch {
            query,
            limit,
            filters,
        } => search::live(configuration, query, limit, *filters)
            .await
            .map(Response::Search),
        Operation::ChatContext { id, context, node } => {
            inspection::view(configuration, id, context, node, false)
                .await
                .map(Response::View)
        }
        Operation::View { id, context, node } => {
            inspection::view(configuration, id, context, node, true)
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
        Operation::Chapters { chat_id, node } => inspection::chapters(configuration, chat_id, node)
            .await
            .map(Response::Chapters),
        Operation::Questions(action) => questions::actions::execute(configuration, *action)
            .await
            .map(|outcome| Response::Questions(Box::new(outcome))),
        Operation::Annotations(request) => annotations::execute(configuration, request)
            .await
            .map(Response::Annotations),
        Operation::Graph(request) => graph::execute(configuration, request)
            .await
            .map(Response::Graph),
        Operation::Status { coverage, project } => {
            inspection::status(configuration, coverage, project.as_deref())
                .await
                .map(|status| Response::Status(Box::new(status)))
        }
        Operation::Doctor => Ok(Response::Doctor(
            doctor::examine(configuration, models).await,
        )),
        Operation::Installation { agents, probe } => installation::inspect(
            agents,
            probe,
            Paths {
                config: Some(configuration.path.clone()),
                models_dir: Some(models.to_path_buf()),
            },
        )
        .await
        .map(Response::Installation),
        Operation::Forget { id } => maintenance::forget(configuration, id)
            .await
            .map(Response::Forget),
        Operation::ModelsInstall => maintenance::install_models(models, configuration)
            .await
            .map(Response::ModelsInstall),
        Operation::ServiceStart { .. }
        | Operation::ServiceStop
        | Operation::InsightsInstall
        | Operation::InsightsUninstall => Err(AppError::internal(
            "the service starts and stops before configuration loads",
        )),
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
        .ok_or_else(|| AppError::configuration("No Mash service is configured. Run `mash init`, which starts one on this computer and connects to it; https://getmash.io/installation/ has the steps. To use a service running elsewhere, set `[server]` with `group_id`, `node_id`, `api_url` and `token_env`"))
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
